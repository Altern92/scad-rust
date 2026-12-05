use crate::output::CliOutput;
use clap::Args;
use std::path::PathBuf;

#[derive(Debug, Args)]
pub(crate) struct Diff {
    /// First STL file or rendered project directory.
    a: PathBuf,
    /// Second STL file or rendered project directory.
    b: PathBuf,
}

impl Diff {
    pub(crate) fn run(self) -> CliOutput {
        CliOutput::from_outcome(
            scad_checks::diff::run(&self.a, &self.b),
            scad_checks::diff::EXIT_MAP,
        )
    }
}
