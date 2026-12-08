use super::positive_arg;
use crate::output::CliOutput;
use scad_checks::printability::{self, PrintabilityOptions};
use std::path::PathBuf;

#[derive(Debug, clap::Args)]
pub(crate) struct OrientPrint {
    #[arg(long)]
    stl: PathBuf,
    #[arg(long, default_value = "fdm_generic")]
    profile: String,
    #[arg(long)]
    profile_file: Option<PathBuf>,
    #[arg(long, default_value_t = 26)]
    candidates: usize,
    #[arg(long, default_value_t = 5)]
    top: usize,
    #[arg(long, value_delimiter=',', num_args=3, value_parser=positive_arg)]
    bed: Option<Vec<f64>>,
}
impl OrientPrint {
    pub(crate) fn run(self) -> CliOutput {
        let loaded = self
            .profile_file
            .map(|p| {
                std::fs::read_to_string(p)
                    .map_err(|e| e.to_string())
                    .and_then(|t| {
                        scad_core::manufacturing_profiles::load_manufacturing_profiles(&t)
                            .map_err(|e| e.to_string())
                    })
            })
            .unwrap_or_else(scad_core::manufacturing_profiles::builtin_manufacturing_profiles);
        let profiles = match loaded {
            Ok(p) => p,
            Err(e) => return CliOutput::usage_error(format!("orient-print: {e}")),
        };
        let Some(profile) = profiles.into_iter().find(|p| p.id == self.profile) else {
            return CliOutput::usage_error(format!(
                "orient-print: unknown profile {}",
                self.profile
            ));
        };
        let axes = match printability::orient::candidates_from_stl(&self.stl, self.candidates) {
            Ok(a) => a,
            Err(e) => {
                return CliOutput {
                    stderr: format!("orient-print: {e}\n"),
                    exit_code: 2,
                    ..Default::default()
                };
            }
        };
        let options = PrintabilityOptions {
            process: printability::PrintProcess::parse(&profile.process).unwrap_or_default(),
            bed: self.bed.map(|v| [v[0], v[1], v[2]]),
            layer: Some(profile.layer_mm),
            inplace_gap: None,
            max_thick: None,
            profile: Some(profile.clone()),
        };
        let mut out = CliOutput::from_outcome(
            printability::orient::run(
                &self.stl,
                &axes,
                self.top,
                profile.overhang_deg,
                profile.nozzle_d_mm,
                Some(profile.min_wall_mm),
                128,
                profile.baseplate_eps_mm,
                options,
            ),
            printability::orient::EXIT_MAP,
        );
        out.stdout = format!("PROFILE {} {}\n{}", profile.id, profile.version, out.stdout);
        out
    }
}
