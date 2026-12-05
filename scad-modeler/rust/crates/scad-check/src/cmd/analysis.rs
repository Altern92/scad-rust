//! Engineering analysis: strength, metal strength and DFM, drawings, dynamics, FEA.

use super::finite_arg;
use crate::output::CliOutput;
use scad_checks::{drawing, dynamics, fea, metal_dfm, metal_strength, strength};
use std::path::PathBuf;

#[derive(Debug, clap::Args)]
pub(crate) struct CheckStrength {
    #[arg(long, default_value = ".")]
    project_dir: PathBuf,
    #[arg(long, default_value = "fasteners.json")]
    fasteners: PathBuf,
    #[arg(long, default_value = "loads.json")]
    loads: PathBuf,
    stls: Vec<PathBuf>,
}

impl CheckStrength {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            project_dir,
            fasteners,
            loads,
            stls,
        } = self;
        CliOutput::from_outcome(
            strength::run(&project_dir, &fasteners, &loads, &stls),
            strength::EXIT_MAP,
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckMetalStrength {
    #[arg(long, default_value = ".")]
    project_dir: PathBuf,
    #[arg(long, default_value = "metal_loads.json")]
    loads: PathBuf,
}

impl CheckMetalStrength {
    pub(crate) fn run(self) -> CliOutput {
        let Self { project_dir, loads } = self;
        CliOutput::from_outcome(
            metal_strength::run(&project_dir, &loads),
            metal_strength::EXIT_MAP,
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckMetalDfm {
    #[arg(long, default_value = ".")]
    project_dir: PathBuf,
    #[arg(long, default_value = "dfm.json")]
    dfm: PathBuf,
    #[arg(long, default_value = "build")]
    build_dir: PathBuf,
}

impl CheckMetalDfm {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            project_dir,
            dfm,
            build_dir,
        } = self;
        CliOutput::from_outcome(
            metal_dfm::run(&project_dir, &dfm, &build_dir),
            metal_dfm::EXIT_MAP,
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckDrawing {
    #[arg(long, default_value = ".")]
    project_dir: PathBuf,
    #[arg(long, default_value = "drawing.json")]
    drawing: PathBuf,
    #[arg(long, default_value = "build")]
    build_dir: PathBuf,
    #[arg(long, conflicts_with_all = ["all", "bom"])]
    part: Option<String>,
    #[arg(long, conflicts_with = "bom")]
    all: bool,
    #[arg(long)]
    bom: bool,
    #[arg(long)]
    third_angle: bool,
    #[arg(long)]
    check_only: bool,
    #[arg(long, default_value_t = 0.05, value_parser = finite_arg)]
    tol: f64,
}

impl CheckDrawing {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            project_dir,
            drawing,
            build_dir,
            part,
            all: _,
            bom,
            third_angle,
            check_only,
            tol,
        } = self;
        CliOutput::from_outcome(
            drawing::run_with_options(
                &project_dir,
                &drawing,
                &build_dir,
                part.as_deref(),
                bom,
                third_angle,
                check_only,
                tol,
            ),
            drawing::EXIT_MAP,
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckDynamics {
    #[arg(long, default_value = ".")]
    project_dir: PathBuf,
    #[arg(long, default_value = "build")]
    build_dir: PathBuf,
    #[arg(long, default_value = "dynamics.json")]
    dynamics: PathBuf,
}

impl CheckDynamics {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            project_dir,
            build_dir,
            dynamics,
        } = self;
        CliOutput::from_outcome(
            dynamics::run(&project_dir, &build_dir, &dynamics),
            dynamics::EXIT_MAP,
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckFea {
    #[arg(long, default_value = ".")]
    project_dir: PathBuf,
    #[arg(long, default_value = "build")]
    build_dir: PathBuf,
    #[arg(long, default_value = "fea.json")]
    fea: PathBuf,
}

impl CheckFea {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            project_dir,
            build_dir,
            fea,
        } = self;
        CliOutput::from_outcome(fea::run(&project_dir, &build_dir, &fea), fea::EXIT_MAP)
    }
}
