use super::positive_arg;
use crate::output::CliOutput;
use scad_checks::printability::{self, PrintabilityOptions};
use std::path::PathBuf;

fn usage(message: String) -> CliOutput {
    CliOutput {
        stderr: format!("orient-print: error: {message}\n"),
        exit_code: 4,
        ..Default::default()
    }
}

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
    #[arg(long, value_delimiter = ',', value_parser = positive_arg)]
    bed: Vec<f64>,
}
impl OrientPrint {
    pub(crate) fn run(self) -> CliOutput {
        let bed = match self.bed[..] {
            [] => None,
            [x, y, z] => Some([x, y, z]),
            _ => return usage("--bed takes X,Y,Z".into()),
        };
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
            Err(e) => return usage(e),
        };
        let Some(profile) = profiles.into_iter().find(|p| p.id == self.profile) else {
            return usage(format!("unknown profile {}", self.profile));
        };
        let options = PrintabilityOptions {
            process: printability::PrintProcess::parse(&profile.process).unwrap_or_default(),
            bed,
            layer: Some(profile.layer_mm),
            inplace_gap: None,
            max_thick: None,
            profile: Some(profile.clone()),
        };
        let mut out = CliOutput::from_outcome(
            printability::orient::run(
                &self.stl,
                self.candidates,
                self.top,
                profile.overhang_deg,
                profile.nozzle_d_mm,
                Some(profile.min_wall_mm),
                // check-printability's default, so its verdict on the best axis matches.
                1500,
                profile.baseplate_eps_mm,
                options,
            ),
            printability::orient::EXIT_MAP,
        );
        out.stdout = format!("PROFILE {} {}\n{}", profile.id, profile.version, out.stdout);
        out
    }
}
