use crate::output::CliOutput;
use scad_checks::wear;
use std::path::PathBuf;

#[derive(Debug, clap::Args)]
pub(crate) struct CheckWear {
    #[arg(long, default_value = ".")]
    project_dir: PathBuf,
    #[arg(long, default_value = "wear.json")]
    wear: PathBuf,
}

impl CheckWear {
    pub(crate) fn run(self) -> CliOutput {
        CliOutput::from_outcome(wear::run(&self.project_dir, &self.wear), wear::EXIT_MAP)
    }
}
