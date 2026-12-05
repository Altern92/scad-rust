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
}

impl Validate {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            project_dir, part, ..
        } = self;
        CliOutput::from_outcome(
            validate::run(&project_dir, part.as_deref()),
            validate::EXIT_MAP,
        )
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
