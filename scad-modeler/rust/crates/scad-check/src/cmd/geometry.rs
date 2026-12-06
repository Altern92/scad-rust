//! Single-part mesh and geometry checks: extents, bores, topology, features, printability.

use super::{finite_arg, nonneg_arg, positive_arg};
use crate::output::CliOutput;
use scad_checks::{
    attachment, bore_candidates, bore_reachability, check_connectivity, check_features,
    check_proportions, check_sensitivity, check_silhouette, check_topology, dimensions,
    printability, slicer_oracle, stl_extent, subfeature_overlap, validation_log, voxel_audit,
};
use std::ffi::OsString;
use std::path::PathBuf;

#[derive(Debug, clap::Args)]
pub(crate) struct DiscoverFeatures {
    project: PathBuf,
}

impl DiscoverFeatures {
    pub(crate) fn run(self) -> CliOutput {
        CliOutput::from_outcome(
            scad_checks::feature_discovery::run(&self.project),
            scad_checks::feature_discovery::EXIT_MAP,
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct StlExtent {
    pub(crate) files: Vec<PathBuf>,
}

impl StlExtent {
    pub(crate) fn run(self) -> CliOutput {
        let Self { files } = self;
        CliOutput::from_outcome(stl_extent::run(&files), stl_extent::EXIT_MAP)
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct VoxelAudit {
    #[arg(required = true)]
    stls: Vec<PathBuf>,
    #[arg(long, default_value_t = 0.1, value_parser = finite_arg)]
    pitch: f64,
    #[arg(long, default_value_t = 0.4, value_parser = finite_arg)]
    min_gap: f64,
}

impl VoxelAudit {
    pub(crate) fn run(self) -> CliOutput {
        CliOutput::from_outcome(
            voxel_audit::run(&self.stls, self.pitch, self.min_gap),
            voxel_audit::EXIT_MAP,
        )
    }
}

/// `stl-extent` argv: `--result-json P` / `--result-json=P` anywhere, every other argument a file.
pub(crate) fn stl_extent_args(args: &[OsString]) -> (Option<PathBuf>, Vec<PathBuf>) {
    let mut result_json = None;
    let mut files = Vec::new();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.to_str() {
            Some("--result-json") => match rest.next() {
                Some(path) => result_json = Some(PathBuf::from(path)),
                None => files.push(PathBuf::from(arg)),
            },
            Some(text) if text.starts_with("--result-json=") => {
                result_json = Some(PathBuf::from(&text["--result-json=".len()..]));
            }
            _ => files.push(PathBuf::from(arg)),
        }
    }
    (result_json, files)
}

#[derive(Debug, clap::Args)]
pub(crate) struct BoreCandidates {
    #[arg(long, required = true)]
    scad: Vec<PathBuf>,
    #[arg(long)]
    part: Option<String>,
}

impl BoreCandidates {
    pub(crate) fn run(self) -> CliOutput {
        let Self { scad, part } = self;
        CliOutput::from_outcome(
            bore_candidates::run(&scad, part.as_deref()),
            bore_candidates::EXIT_MAP,
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckTopology {
    #[arg(long)]
    stl: PathBuf,
    #[arg(long)]
    scad: PathBuf,
}

impl CheckTopology {
    pub(crate) fn run(self) -> CliOutput {
        let Self { stl, scad } = self;
        CliOutput::from_outcome(check_topology::run(&stl, &scad), check_topology::EXIT_MAP)
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckConnectivity {
    #[arg(long)]
    stl: PathBuf,
    #[arg(long)]
    scad: PathBuf,
}

impl CheckConnectivity {
    pub(crate) fn run(self) -> CliOutput {
        let Self { stl, scad } = self;
        CliOutput::from_outcome(
            check_connectivity::run(&stl, &scad),
            check_connectivity::EXIT_MAP,
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckProportions {
    #[arg(long)]
    scad: PathBuf,
    #[arg(long)]
    stl: PathBuf,
}

impl CheckProportions {
    pub(crate) fn run(self) -> CliOutput {
        let Self { scad, stl } = self;
        CliOutput::from_outcome(
            check_proportions::run(&scad, &stl),
            check_proportions::EXIT_MAP,
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckSensitivity {
    #[arg(long)]
    scad: PathBuf,
    #[arg(long)]
    stl: PathBuf,
}

impl CheckSensitivity {
    pub(crate) fn run(self) -> CliOutput {
        let Self { scad, stl } = self;
        CliOutput::from_outcome(
            check_sensitivity::run(&scad, &stl),
            check_sensitivity::EXIT_MAP,
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckFeatures {
    #[arg(long)]
    stl: PathBuf,
    #[arg(long)]
    scad: PathBuf,
    #[arg(long, default_value_t = 0.05, allow_negative_numbers = true, value_parser = nonneg_arg)]
    tol: f64,
}

impl CheckFeatures {
    pub(crate) fn run(self) -> CliOutput {
        let Self { stl, scad, tol } = self;
        CliOutput::from_outcome(
            check_features::run(&stl, &scad, tol),
            check_features::EXIT_MAP,
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckSilhouette {
    #[arg(long)]
    scad: PathBuf,
    #[arg(long)]
    stl: PathBuf,
}

impl CheckSilhouette {
    pub(crate) fn run(self) -> CliOutput {
        let Self { scad, stl } = self;
        CliOutput::from_outcome(
            check_silhouette::run(&scad, &stl),
            check_silhouette::EXIT_MAP,
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckAttachment {
    #[arg(long)]
    attachments: PathBuf,
    stls: Vec<PathBuf>,
}

impl CheckAttachment {
    pub(crate) fn run(self) -> CliOutput {
        let Self { attachments, stls } = self;
        CliOutput::from_outcome(attachment::run(&attachments, &stls), attachment::EXIT_MAP)
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckSubfeatureOverlap {
    stls: Vec<PathBuf>,
    #[arg(
        long,
        default_value_t = 0.5,
        allow_negative_numbers = true,
        value_parser = nonneg_arg,
        help = "Fail above this overlap volume (default 0.5 mm^3)"
    )]
    max_overlap_mm3: f64,
    #[arg(long)]
    exempt: Option<PathBuf>,
}

impl CheckSubfeatureOverlap {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            stls,
            max_overlap_mm3,
            exempt,
        } = self;
        let outcome = subfeature_overlap::run(&stls, max_overlap_mm3, exempt.as_deref());
        let code = subfeature_overlap::EXIT_MAP.code_for(&outcome.verdict);
        let args: Vec<_> = std::env::args_os()
            .skip(2)
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        let command = format!("check_subfeature_overlap.py {}", args.join(" "));
        validation_log::log_run(
            "subfeature_overlap",
            code,
            &command,
            &validation_log::label_for_exit(code),
            None,
        );
        CliOutput::from_outcome(outcome, subfeature_overlap::EXIT_MAP)
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckDimensions {
    #[arg(long, required = true)]
    stl: PathBuf,
    #[arg(long, required = true)]
    scad: PathBuf,
    #[arg(long = "fn", value_parser = nonneg_arg)]
    fn_: Option<f64>,
    #[arg(long, value_parser = positive_arg)]
    fa: Option<f64>,
    #[arg(long, value_parser = positive_arg)]
    fs: Option<f64>,
    #[arg(long, value_parser = nonneg_arg)]
    abs_tol: Option<f64>,
    #[arg(long, value_parser = nonneg_arg)]
    rel_tol: Option<f64>,
    #[arg(long, default_value_t = 0.005, value_parser = nonneg_arg)]
    floor: f64,
}

impl CheckDimensions {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            stl,
            scad,
            fn_,
            fa,
            fs,
            abs_tol,
            rel_tol,
            floor,
        } = self;
        CliOutput::from_outcome(
            dimensions::run(&stl, &scad, fn_, fa, fs, abs_tol, rel_tol, floor),
            dimensions::EXIT_MAP,
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckBoreReachability {
    #[arg(long)]
    bores: PathBuf,
    #[arg(value_name = "STL")]
    stls: Vec<PathBuf>,
}

impl CheckBoreReachability {
    pub(crate) fn run(self) -> CliOutput {
        let Self { bores, stls } = self;
        CliOutput::from_outcome(
            bore_reachability::run(&bores, &stls),
            bore_reachability::EXIT_MAP,
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckPrintability {
    #[arg(long, required = true)]
    stl: PathBuf,
    #[arg(long, default_value = "0,0,1")]
    build_axis: String,
    #[arg(long, num_args = 3, value_names = ["X", "Y", "Z"], allow_negative_numbers = true, value_parser = finite_arg)]
    bed: Vec<f64>,
    #[arg(long, value_parser = finite_arg)]
    layer: Option<f64>,
    #[arg(long, default_value_t = 45.0, value_parser = finite_arg)]
    overhang_deg: f64,
    #[arg(long, default_value_t = 0.4, value_parser = finite_arg)]
    nozzle_d: f64,
    #[arg(long, value_parser = finite_arg)]
    min_wall: Option<f64>,
    #[arg(long, default_value_t = 1500)]
    wall_samples: usize,
    #[arg(long, default_value_t = 0.05, value_parser = finite_arg)]
    baseplate_eps: f64,
    #[arg(long, default_value = "fdm", value_parser = ["fdm", "sla", "sls"])]
    process: String,
    #[arg(long, value_parser = finite_arg)]
    inplace_gap: Option<f64>,
    #[arg(long, value_parser = finite_arg)]
    max_thick: Option<f64>,
}

impl CheckPrintability {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            stl,
            build_axis,
            bed,
            layer,
            overhang_deg,
            nozzle_d,
            min_wall,
            wall_samples,
            baseplate_eps,
            process,
            inplace_gap,
            max_thick,
        } = self;
        let axis: Result<Vec<f64>, _> = build_axis.split(',').map(str::parse).collect();
        match axis {
            Ok(v) if v.len() == 3 => CliOutput::from_outcome(
                printability::run_with_options(
                    &stl,
                    [v[0], v[1], v[2]],
                    overhang_deg,
                    nozzle_d,
                    min_wall,
                    wall_samples,
                    baseplate_eps,
                    printability::PrintabilityOptions {
                        process: printability::PrintProcess::parse(&process).unwrap_or_default(),
                        bed: bed.last_chunk().copied(),
                        layer,
                        inplace_gap,
                        max_thick,
                    },
                ),
                printability::EXIT_MAP,
            ),
            _ => CliOutput::usage_error(format!(
                "error: --build-axis must be 3 comma-separated numbers, got {build_axis:?}"
            )),
        }
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct SlicerOracle {
    #[arg(required = true)]
    stls: Vec<PathBuf>,
    #[arg(long, default_value = "Bambu Lab X1 Carbon 0.4 nozzle")]
    machine: String,
    #[arg(long, default_value = "0.20mm Standard @BBL X1C")]
    process: String,
    #[arg(long, default_value = "Bambu PLA Basic @BBL X1C")]
    filament: String,
}

impl SlicerOracle {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            stls,
            machine,
            process,
            filament,
        } = self;
        CliOutput::from_outcome(
            slicer_oracle::run(&stls, &machine, &process, &filament),
            slicer_oracle::EXIT_MAP,
        )
    }
}
