use crate::output::CliOutput;
use scad_core::{Outcome, Verdict};
use std::path::PathBuf;

#[derive(Debug, clap::Args)]
pub(crate) struct Materials {
    /// Emit profile rows as JSON.
    #[arg(long)]
    json: bool,
    /// Materials TOML file (defaults to the shipped database).
    #[arg(long, default_value = "scad-modeler/materials/materials.toml")]
    file: PathBuf,
}

impl Materials {
    pub(crate) fn run(self) -> CliOutput {
        let result = std::fs::read_to_string(&self.file)
            .map_err(|e| format!("{}: {e}", self.file.display()))
            .and_then(|s| scad_core::materials::load_materials(&s));
        match result {
            Ok(profiles) => {
                let rows: Vec<_>=profiles.iter().map(|p| serde_json::json!({"id":p.id,"material":p.material,"evidence":p.evidence,"symmetry":p.symmetry,"pd_status":p.positive_definite_status().unwrap_or("invalid"),"checked_by":p.checked_by,"source":p.source})).collect();
                let stdout = if self.json {
                    format!(
                        "{}\n",
                        serde_json::to_string_pretty(&rows).unwrap_or_default()
                    )
                } else {
                    profiles
                        .iter()
                        .map(|p| {
                            format!(
                                "{}\t{}\t{}\t{}\t{}\t{}\t{}",
                                p.id,
                                p.material,
                                p.evidence,
                                p.symmetry,
                                p.positive_definite_status().unwrap_or("invalid"),
                                p.checked_by,
                                p.source
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n")
                        + "\n"
                };
                CliOutput {
                    stdout,
                    exit_code: 0,
                    verdict: (&scad_core::Verdict::Done).into(),
                    ..CliOutput::default()
                }
            }
            Err(reason) => CliOutput::from_outcome(
                Outcome::new(Verdict::Usage(reason.clone()), vec![]).with_stderr(vec![reason]),
                scad_core::ExitMap {
                    pass: 0,
                    fail: 3,
                    degraded: None,
                    usage: 4,
                    extra: &[],
                },
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipped_database_cli_rows_include_pd_and_partial_profiles() {
        let output = Materials {
            json: false,
            file: PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../../materials/materials.toml"),
        }
        .run();
        assert_eq!(output.exit_code, 0, "{}", output.stderr);
        let rows: Vec<_> = output.stdout.lines().collect();
        assert_eq!(rows.len(), 6);
        let row = |id: &str| rows.iter().find(|line| line.starts_with(id)).unwrap();
        assert!(row("pla_song2017_machined_ud").contains("positive definite"));
        assert!(
            row("pla_bartosiak2023_flat_asprinted")
                .contains("partial: not a full stiffness matrix")
        );
        assert!(row("pla_bartosiak2023_rve").contains("positive definite"));
        assert!(
            row("petg_mercado2020_compression").contains("partial: not a full stiffness matrix")
        );
        assert!(
            row("pla_matsika_klossa_2024_cte").contains("partial: not a full stiffness matrix")
        );
        assert!(row("pla_issabayeva_2023_cte").contains("partial: not a full stiffness matrix"));
    }

    #[test]
    fn broken_database_is_a_usage_error_naming_non_pd_profile() {
        let data = include_str!("../../../../../materials/materials.toml")
            .replace("nu12 = 0.28", "nu12 = 0.9");
        let path = std::env::temp_dir().join(format!("materials-bad-{}.toml", std::process::id()));
        std::fs::write(&path, data).unwrap();
        let output = Materials {
            json: false,
            file: path.clone(),
        }
        .run();
        let _ = std::fs::remove_file(path);
        assert_eq!(output.exit_code, 4);
        assert!(output.stderr.contains("pla_bartosiak2023_rve"));
        assert!(output.stderr.contains("positive-definite"));
    }
}
