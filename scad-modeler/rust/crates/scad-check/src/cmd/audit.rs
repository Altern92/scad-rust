use crate::output::CliOutput;
use std::path::PathBuf;

#[derive(Debug, clap::Args)]
pub(crate) struct Audit {
    project: PathBuf,
}

impl Audit {
    pub(crate) fn run(self) -> CliOutput {
        CliOutput::from_outcome(
            scad_checks::audit::run(&self.project),
            scad_checks::audit::EXIT_MAP,
        )
    }
}
