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
    #[arg(value_parser = ["approve", "status"])]
    action: String,
    /// Project test file (default <project-dir>/scad_tests.json).
    file: Option<PathBuf>,
    #[arg(long)]
    quote: Option<String>,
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
            profile,
            project_dir,
        } = self;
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
