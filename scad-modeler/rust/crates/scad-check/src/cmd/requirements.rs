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
        if action == "verify" {
            let approved = file.unwrap_or_else(|| PathBuf::from("approved.json"));
            return match super::variants::verify_approved(&project_dir, &approved) {
                Ok(()) => CliOutput {
                    stdout: "APPROVED_VARIANT: VERIFIED\n".into(),
                    exit_code: 0,
                    verdict: Some("PASS"),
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
            ) {
                Ok(()) => CliOutput {
                    stdout: format!("APPROVED_VARIANT: {variant}\n"),
                    exit_code: 0,
                    verdict: Some("PASS"),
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
        let env_profile =
            std::env::var("SCAD_REQUIREMENTS_PROFILE").unwrap_or_else(|_| "all".into());
        CliOutput::from_outcome(
            requirements::approval(
                &action,
                &project_dir,
                &file,
                profile.as_deref().unwrap_or(&env_profile),
                quote.as_deref(),
            ),
            requirements::EXIT_MAP,
        )
    }
}

/// Verdict label of a variant approval refusal, read from its exit code (requirements::EXIT_MAP):
/// a REJECTED variant or failed verification is 3, a PROVISIONAL variant or inconclusive rerun 5.
fn variant_verdict(exit_code: i32) -> Option<&'static str> {
    match exit_code {
        3 => Some("FAIL"),
        5 => Some("INCONCLUSIVE"),
        _ => None,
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
        CliOutput::from_outcome(
            requirements::release_gate(&project_dir, &file, &profile),
            requirements::EXIT_MAP,
        )
    }
}
