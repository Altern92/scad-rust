//! Requirement coverage of a project test file: coverage, test, approval, release-gate.

use crate::output::CliOutput;
use scad_checks::requirements;
use std::path::PathBuf;

#[derive(Debug, clap::Args)]
pub(crate) struct Coverage {
    /// Project test file (default <project-dir>/scad_tests.json).
    file: Option<PathBuf>,
    #[arg(long, default_value = ".")]
    project_dir: PathBuf,
}

impl Coverage {
    pub(crate) fn run(self) -> CliOutput {
        let Self { file, project_dir } = self;
        let file = file.unwrap_or_else(|| project_dir.join(requirements::DEFAULT_FILE));
        CliOutput::from_outcome(
            requirements::coverage(&project_dir, &file),
            requirements::EXIT_MAP,
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct Test {
    /// Project test file (default <project-dir>/scad_tests.json).
    file: Option<PathBuf>,
    #[arg(long, default_value = ".")]
    project_dir: PathBuf,
}

impl Test {
    pub(crate) fn run(self) -> CliOutput {
        let Self { file, project_dir } = self;
        let file = file.unwrap_or_else(|| project_dir.join(requirements::DEFAULT_FILE));
        CliOutput::from_outcome(
            requirements::test(&project_dir, &file),
            requirements::EXIT_MAP,
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct Approval {
    #[arg(value_parser = ["approve", "status", "verify"])]
    action: String,
    /// Project test file (default <project-dir>/scad_tests.json).
    file: Option<PathBuf>,
    #[arg(long)]
    quote: Option<String>,
    #[arg(long, requires = "quote")]
    variant: Option<String>,
    /// Requirement profile (falls back to SCAD_REQUIREMENTS_PROFILE, then all).
    #[arg(long)]
    profile: Option<String>,
    #[arg(long, default_value = ".")]
    project_dir: PathBuf,
}

impl Approval {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            action,
            file,
            quote,
            variant,
            profile,
            project_dir,
        } = self;
        let requested_profile = profile
            .clone()
            .or_else(|| std::env::var("SCAD_REQUIREMENTS_PROFILE").ok());
        let selected_profile = requested_profile.as_deref().unwrap_or("all");
        if action == "verify" {
            let approved = file.unwrap_or_else(|| PathBuf::from("approved.json"));
            return match super::variants::verify_approved(
                &project_dir,
                &approved,
                requested_profile.as_deref(),
            ) {
                Ok(checked) => CliOutput {
                    stdout: "APPROVED_VARIANT: VERIFIED\n".into(),
                    exit_code: 0,
                    verdict: (&scad_core::Verdict::Pass(checked)).into(),
                    data: Some(
                        serde_json::json!({"variant_approval":{"status":"VERIFIED","file":approved.display().to_string()}}),
                    ),
                    ..CliOutput::default()
                },
                Err((exit_code, message)) => CliOutput {
                    stderr: format!("ERROR: {message}\n"),
                    exit_code,
                    verdict: variant_verdict(exit_code),
                    data: Some(
                        serde_json::json!({"variant_approval":{"status":"REFUSED","reason":message}}),
                    ),
                    ..CliOutput::default()
                },
            };
        }
        if action == "approve"
            && let Some(variant) = variant
        {
            return match super::variants::approve_variant(
                &project_dir,
                &variant,
                quote.as_deref().unwrap_or(""),
                selected_profile,
            ) {
                Ok(()) => CliOutput {
                    stdout: format!("APPROVED_VARIANT: {variant}\n"),
                    exit_code: 0,
                    verdict: (&scad_core::Verdict::Done).into(),
                    data: Some(
                        serde_json::json!({"variant_approval":{"status":"APPROVED","variant":variant}}),
                    ),
                    ..CliOutput::default()
                },
                Err((exit_code, message)) => CliOutput {
                    stderr: format!("ERROR: {message}\n"),
                    exit_code,
                    verdict: variant_verdict(exit_code),
                    data: Some(
                        serde_json::json!({"variant_approval":{"status":"REFUSED","variant":variant,"reason":message}}),
                    ),
                    ..CliOutput::default()
                },
            };
        }
        let file = file.unwrap_or_else(|| project_dir.join(requirements::DEFAULT_FILE));
        let mut output = CliOutput::from_outcome(
            requirements::approval(
                &action,
                &project_dir,
                &file,
                selected_profile,
                quote.as_deref(),
            ),
            requirements::EXIT_MAP,
        );
        if action == "status" {
            let approved_path = project_dir.join("approved.json");
            if let Ok(bytes) = std::fs::read(approved_path)
                && let Ok(approved) = serde_json::from_slice::<serde_json::Value>(&bytes)
            {
                let stale = super::variants::stale_freshness(
                    &approved,
                    super::variants::freshness_profile(&approved, requested_profile.as_deref()),
                );
                if stale.len() == 1 && stale[0].starts_with("no freshness manifest") {
                    output
                        .stdout
                        .push_str("APPROVAL_STATUS: no freshness manifest (approved before 2.2)\n");
                } else if !stale.is_empty() {
                    output.stdout.push_str(&format!(
                        "APPROVAL_STATUS: STALE (stale evidence: {})\n",
                        stale.join("; ")
                    ));
                    output.exit_code = 2;
                    output.verdict =
                        (&scad_core::Verdict::Degraded("approval freshness is stale".into()))
                            .into();
                    let data = output.data.get_or_insert_with(|| serde_json::json!({}));
                    data["verdict"] = serde_json::Value::String("NOT_CHECKED".into());
                }
            }
        }
        if action == "approve" {
            let failed = requirements::unselected_failed_checks(&project_dir, &file);
            for check in failed {
                output.stdout.push_str(&format!(
                    "CHECK_RESULT {check}=FAIL (no requirement covers it)\n"
                ));
            }
            for check in requirements::unselected_inconclusive_checks(&project_dir, &file) {
                output.stdout.push_str(&format!(
                    "CHECK_RESULT {check}=INCONCLUSIVE (no requirement covers it)\n"
                ));
            }
        }
        output
    }
}

/// Verdict label of a variant approval refusal, read from its exit code (requirements::EXIT_MAP):
/// a REJECTED variant or failed verification is 3, a PROVISIONAL variant or inconclusive rerun 5.
fn variant_verdict(exit_code: i32) -> crate::output::VerdictName {
    match exit_code {
        3 => (&scad_core::Verdict::Fail).into(),
        5 => (&scad_core::Verdict::Inconclusive("variant approval is inconclusive".into())).into(),
        _ => crate::output::VerdictName::default(),
    }
}

#[cfg(test)]
mod variant_verdict_tests {
    use super::variant_verdict;

    #[test]
    fn variant_refusal_exit_three_is_fail() {
        assert_eq!(variant_verdict(3).name(), Some("FAIL"));
    }

    #[test]
    fn provisional_variant_exit_five_is_inconclusive() {
        assert_eq!(variant_verdict(5).name(), Some("INCONCLUSIVE"));
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct ReleaseGate {
    /// Project test file (default <project-dir>/scad_tests.json).
    file: Option<PathBuf>,
    #[arg(long)]
    profile: String,
    #[arg(long, default_value = ".")]
    project_dir: PathBuf,
}

impl ReleaseGate {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            file,
            profile,
            project_dir,
        } = self;
        let file = file.unwrap_or_else(|| project_dir.join(requirements::DEFAULT_FILE));
        let mut output = CliOutput::from_outcome(
            requirements::release_gate(&project_dir, &file, &profile),
            requirements::EXIT_MAP,
        );
        if output.exit_code == 0 {
            let approved_path = project_dir.join("approved.json");
            if let Ok(bytes) = std::fs::read(approved_path)
                && let Ok(approved) = serde_json::from_slice::<serde_json::Value>(&bytes)
            {
                let stale = super::variants::stale_freshness(
                    &approved,
                    super::variants::freshness_profile(&approved, Some(&profile)),
                );
                if !(stale.len() == 1 && stale[0].starts_with("no freshness manifest"))
                    && stale
                        .iter()
                        .any(|entry| !entry.contains("UNVERIFIED (unavailable)"))
                {
                    output.stdout = format!(
                        "APPROVAL_STATUS: STALE (stale evidence: {})\nRELEASE_STATUS: BLOCKED (approval stale)\n",
                        stale.join("; ")
                    );
                    output.exit_code = 2;
                    output.verdict =
                        (&scad_core::Verdict::Degraded("approval freshness is stale".into()))
                            .into();
                    let data = output.data.get_or_insert_with(|| serde_json::json!({}));
                    data["verdict"] = serde_json::Value::String("NOT_CHECKED".into());
                }
            }
        }
        output
    }
}
