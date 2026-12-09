//! Multi-part assembly checks: behavior, fasteners, motion, collisions, fits, stackups.

use super::{finite_arg, nonneg_arg, positive_arg};
use crate::output::CliOutput;
use scad_checks::{
    assembly_sequence, behavior, check_fits, check_joint_graph, check_relations, check_stackup,
    collisions, fasteners, motion_sweep, service_access,
};
use scad_core::ExitMap;
use std::path::PathBuf;

pub(crate) const CHECK_JOINT_GRAPH_EXIT: ExitMap = check_joint_graph::EXIT_MAP;

fn behavior_define(definition: &str) -> Result<(String, String), String> {
    definition
        .split_once('=')
        .filter(|(name, value)| !name.is_empty() && !value.is_empty())
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .ok_or_else(|| "expected NAME=VALUE".into())
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckServiceAccess {
    #[arg(long, default_value = ".")]
    project_dir: PathBuf,
    #[arg(long)]
    positioned: Option<PathBuf>,
    #[arg(long)]
    maintenance: Option<PathBuf>,
    #[arg(long, default_value_t = 0.4)]
    step_mm: f64,
    #[arg(long, default_value_t = 0.1)]
    eps_mm: f64,
    #[arg(long, default_value_t = 30.0)]
    time_budget: f64,
}
impl CheckServiceAccess {
    pub(crate) fn run(self) -> CliOutput {
        CliOutput::from_outcome(
            service_access::run(
                &self.project_dir,
                self.positioned.as_deref(),
                self.maintenance.as_deref(),
                self.step_mm,
                self.eps_mm,
                self.time_budget,
            ),
            service_access::EXIT_MAP,
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckBehavior {
    #[arg(long, default_value = ".")]
    project_dir: PathBuf,
    #[arg(long, default_value = "behavior.json")]
    behavior: PathBuf,
    #[arg(short = 'D', value_name = "NAME=VALUE", value_parser = behavior_define)]
    defines: Vec<(String, String)>,
}

impl CheckBehavior {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            project_dir,
            behavior,
            defines,
        } = self;
        let model = scad_checks::model::instances(&project_dir, None);
        CliOutput::from_outcome(
            behavior::run(&project_dir, &behavior, &model, &defines),
            behavior::EXIT_MAP,
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckFasteners {
    #[arg(long, default_value = ".")]
    project_dir: PathBuf,
    #[arg(long, default_value = "fasteners.json")]
    fasteners: PathBuf,
    stls: Vec<PathBuf>,
}

impl CheckFasteners {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            project_dir,
            fasteners,
            stls,
        } = self;
        CliOutput::from_outcome(
            fasteners::run(&project_dir, &fasteners, &stls),
            fasteners::EXIT_MAP,
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct MotionSweep {
    #[arg(long)]
    joints: PathBuf,
    #[arg(long, value_parser = finite_arg)]
    step_deg: Option<f64>,
    #[arg(long = "json")]
    json_output: Option<PathBuf>,
    stls: Vec<PathBuf>,
}

impl MotionSweep {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            joints,
            step_deg,
            json_output,
            stls,
        } = self;
        CliOutput::from_outcome(
            motion_sweep::run(&joints, &stls, step_deg, json_output.as_deref()),
            motion_sweep::EXIT_MAP,
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckJointGraph {
    #[arg(long, default_value = ".")]
    project_dir: PathBuf,
    #[arg(long)]
    geometry: Option<PathBuf>,
}

impl CheckJointGraph {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            project_dir,
            geometry,
        } = self;
        CliOutput::from_outcome(
            check_joint_graph::run(&project_dir, geometry.as_deref()),
            CHECK_JOINT_GRAPH_EXIT,
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckCollisions {
    #[arg(long, default_value_t = 0.0, value_parser = finite_arg)]
    min_clearance: f64,
    #[arg(long)]
    expected_contacts: Option<PathBuf>,
    #[arg(long)]
    strict: bool,
    #[arg(long, default_value_t = 0.05, value_parser = finite_arg)]
    touch_tolerance: f64,
    #[arg(long, default_value_t = 0.2, value_parser = finite_arg)]
    near_miss_tolerance: f64,
    stls: Vec<PathBuf>,
}

impl CheckCollisions {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            min_clearance,
            expected_contacts,
            strict,
            touch_tolerance,
            near_miss_tolerance,
            stls,
        } = self;
        CliOutput::from_outcome(
            collisions::run(
                &stls,
                min_clearance,
                expected_contacts.as_deref(),
                strict,
                touch_tolerance,
                near_miss_tolerance,
            ),
            collisions::EXIT_MAP,
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckRelations {
    #[arg(long, default_value = ".")]
    project_dir: PathBuf,
    #[arg(long, default_value = "relations.json")]
    relations: PathBuf,
}

impl CheckRelations {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            project_dir,
            relations,
        } = self;
        CliOutput::from_outcome(
            check_relations::run(&project_dir, &relations),
            check_relations::EXIT_MAP,
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckFits {
    #[arg(long, default_value = ".")]
    project_dir: PathBuf,
    #[arg(long)]
    positioned: Option<PathBuf>,
    #[arg(long)]
    joints: Option<PathBuf>,
    #[arg(long, default_value_t = 0.05, value_parser = finite_arg)]
    tol: f64,
    #[arg(long = "meas-tol", default_value_t = 0.01, value_parser = finite_arg)]
    meas_tol: f64,
    #[arg(long, default_value_t = 0.3, value_parser = finite_arg)]
    near: f64,
    #[arg(long = "min-area", default_value_t = 1.0, value_parser = finite_arg)]
    min_area: f64,
    #[arg(long)]
    strict: bool,
}

impl CheckFits {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            project_dir,
            positioned,
            joints,
            tol,
            meas_tol,
            near,
            min_area,
            strict,
        } = self;
        CliOutput::from_outcome(
            check_fits::run(
                &project_dir,
                positioned.as_deref(),
                joints.as_deref(),
                check_fits::FitOptions {
                    tolerance: tol,
                    measurement_tolerance: meas_tol,
                    near_distance: near,
                    minimum_area: min_area,
                    strict,
                },
            ),
            check_fits::EXIT_MAP,
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckAssemblySequence {
    #[arg(long, default_value = ".")]
    project_dir: PathBuf,
    #[arg(long)]
    positioned: Option<PathBuf>,
    #[arg(long)]
    exceptions: Option<PathBuf>,
    #[arg(long, default_value_t = 0.05, allow_negative_numbers = true, value_parser = nonneg_arg)]
    clearance: f64,
    #[arg(long, default_value_t = 60.0, allow_negative_numbers = true, value_parser = positive_arg)]
    time_budget: f64,
}

impl CheckAssemblySequence {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            project_dir,
            positioned,
            exceptions,
            clearance,
            time_budget,
        } = self;
        CliOutput::from_outcome(
            assembly_sequence::run(
                &project_dir,
                positioned.as_deref(),
                exceptions.as_deref(),
                clearance,
                time_budget,
            ),
            assembly_sequence::EXIT_MAP,
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckStackup {
    #[arg(long, default_value = ".")]
    project_dir: PathBuf,
    #[arg(long, default_value = "stackup.json")]
    stackup: PathBuf,
}

impl CheckStackup {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            project_dir,
            stackup,
        } = self;
        CliOutput::from_outcome(
            check_stackup::run(&project_dir, &stackup),
            check_stackup::EXIT_MAP,
        )
    }
}
