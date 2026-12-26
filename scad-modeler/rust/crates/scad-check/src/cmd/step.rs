//! STEP interchange: check-step, import-step, export-step.

use super::positive_arg;
use crate::output::CliOutput;
use scad_checks::step;
use scad_core::Outcome;
use std::path::PathBuf;

#[derive(Debug, clap::Args)]
pub(crate) struct CheckStep {
    #[arg(long)]
    step: PathBuf,
    #[arg(long)]
    stl: PathBuf,
}

impl CheckStep {
    pub(crate) fn run(self) -> CliOutput {
        let Self { step, stl } = self;
        CliOutput::from_outcome(step::run(&step, &stl), step::EXIT_MAP)
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct ImportStep {
    #[arg(long)]
    step: PathBuf,
    #[arg(long)]
    output: PathBuf,
    #[arg(long)]
    json: bool,
}

impl ImportStep {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            step: input,
            output,
            json,
        } = self;
        let outcome = match step::import_step_stl(&input, &output) {
            Ok(()) => match step::check_geometric_validation_properties(&input) {
                Ok(result) => {
                    let (verdict, mut lines) = match result {
                        step::GvpCheck::NoneDeclared => {
                            (scad_core::Verdict::Done, vec!["NOT CHECKED gvp".to_owned()])
                        }
                        step::GvpCheck::Compared { count, lines } => (
                            scad_core::Checked::new(count)
                                .map_or(scad_core::Verdict::Done, scad_core::Verdict::Passed),
                            lines,
                        ),
                        step::GvpCheck::DeclaredButNotCompared { reason } => (
                            scad_core::Verdict::Degraded(reason.clone()),
                            vec![format!("NOT CHECKED gvp: {reason}")],
                        ),
                    };
                    lines.insert(0, format!("STL {}", output.display()));
                    if let Ok(source) = std::fs::read_to_string(&input)
                        && let Some(deviation) = step::faceted_deviation_mm(&source)
                    {
                        lines.insert(
                            1,
                            format!("NOTE faceted export, declared deviation {} mm", deviation),
                        );
                    }
                    Outcome::new(verdict, lines)
                }
                Err(error) if error.starts_with("FAIL gvp ") => {
                    Outcome::new(scad_core::Verdict::Fail, vec![]).with_stderr(vec![error])
                }
                Err(error) => Outcome::new(
                    scad_core::Verdict::Inconclusive("step-inconclusive".to_owned()),
                    vec![],
                )
                .with_stderr(vec![format!("NOT CHECKED gvp: {error}")]),
            },
            Err(error)
                if error.kind() == std::io::ErrorKind::InvalidData
                    && error.to_string().starts_with("INCONCLUSIVE:") =>
            {
                Outcome::new(
                    scad_core::Verdict::Inconclusive("step-occt-failure".to_owned()),
                    vec![],
                )
                .with_stderr(vec![error.to_string()])
            }
            // The STEP may be valid; this build's reader or tessellator could not prove it
            // (same rule as check-step: unproven is step-inconclusive, not FAIL).
            Err(error)
                if error.kind() == std::io::ErrorKind::InvalidData
                    && (error
                        .to_string()
                        .starts_with("STEP uses an unsupported surface/entity")
                        || error.to_string().starts_with("STEP importer could not ")
                        || error.to_string().starts_with("STEP failed proof:")) =>
            {
                // An unproven import never yields FAIL (exit 3 needs a proven defect); only say why it is NOT CHECKED.
                match step::check_geometric_validation_properties(&input) {
                    Ok(step::GvpCheck::DeclaredButNotCompared { reason }) => Outcome::new(
                        scad_core::Verdict::Degraded(reason.clone()),
                        vec![format!("NOT CHECKED gvp: {reason}")],
                    ),
                    _ => Outcome::new(
                        scad_core::Verdict::Inconclusive("step-inconclusive".to_owned()),
                        vec![],
                    )
                    .with_stderr(vec![format!("NOT CHECKED STEP import: {error}")]),
                }
            }
            Err(error)
                if error.to_string().contains("assembly occurrence")
                    && error.to_string().contains("missing product definition") =>
            {
                Outcome::new(scad_core::Verdict::Usage(error.to_string()), vec![])
                    .with_stderr(vec![format!("ERROR: {error}")])
            }
            Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
                Outcome::new(scad_core::Verdict::Fail, vec![])
                    .with_stderr(vec![format!("FAIL STEP import: {error}")])
            }
            Err(error) => Outcome::new(scad_core::Verdict::Usage(error.to_string()), vec![])
                .with_stderr(vec![format!("ERROR: {error}")]),
        };
        let mut output = CliOutput::from_outcome(outcome, step::EXIT_MAP);
        if json && output.exit_code == 0 {
            match step::import_step_parts(&input) {
                Ok(parts) => {
                    let mut metadata = std::fs::read_to_string(&input)
                        .map(|source| step::material_properties(&source))
                        .unwrap_or_else(|_| step::StepMaterial {
                            name: None,
                            density_kg_m3: None,
                            material_id: None,
                        });
                    if let Some(name) = metadata.name.as_deref() {
                        let profiles = scad_core::materials::load_materials(include_str!(
                            "../../../../../materials/materials.toml"
                        ));
                        metadata.material_id = profiles.ok().and_then(|profiles| {
                            profiles
                                .into_iter()
                                .find(|profile| profile.id == name)
                                .map(|p| scad_core::model::MaterialId(p.id))
                        });
                    }
                    let parts = parts
                        .into_iter()
                        .map(|part| {
                            serde_json::json!({
                                "product_name": part.product_name,
                                "product_id": part.product_id,
                                "instance_id": part.instance_id,
                                "transform": part.transform,
                                "volume": part.volume,
                                "bbox": part.bbox,
                                "properties": { "material": { "name": metadata.name, "density_kg_m3": metadata.density_kg_m3, "material_id": metadata.material_id.as_ref().map(|id| id.0.as_str()) } },
                            })
                        })
                        .collect::<Vec<_>>();
                    output.stdout = format!("{}\n", serde_json::json!({"parts": parts}));
                }
                Err(error) => {
                    output.stdout.clear();
                    output.stderr = format!("ERROR: {error}\n");
                    output.exit_code = 4;
                }
            }
        }
        output
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct ExportStep {
    #[arg(long)]
    output: PathBuf,
    #[arg(long, conflicts_with_all = ["stl", "box_mm", "deviation_mm"])]
    step: Option<PathBuf>,
    #[arg(
        long,
        conflicts_with = "box_mm",
        conflicts_with = "step",
        required_unless_present_any = ["box_mm", "step"],
        requires = "deviation_mm"
    )]
    stl: Option<PathBuf>,
    #[arg(long, requires = "stl", conflicts_with_all = ["box_mm", "step"], value_parser = positive_arg)]
    deviation_mm: Option<f64>,
    #[arg(
        long,
        value_delimiter = ',',
        num_args = 3,
        allow_negative_numbers = true,
        value_parser = positive_arg,
        conflicts_with = "step"
    )]
    box_mm: Vec<f64>,
}

impl ExportStep {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            output,
            step: brep,
            stl,
            deviation_mm,
            box_mm,
        } = self;
        let result = match (brep, stl) {
            (Some(input), None) => step::export_brep_step(&input, &output),
            (Some(_), Some(_)) => unreachable!("clap rejects conflicting STEP export inputs"),
            (None, Some(input)) => deviation_mm.map_or_else(
                || {
                    Err(std::io::Error::other(
                        "--deviation-mm is required with --stl",
                    ))
                },
                |deviation| step::export_stl_step(&input, &output, deviation),
            ),
            (None, None) => <[f64; 3]>::try_from(box_mm)
                .map_err(|_| std::io::Error::other("--box-mm needs x,y,z dimensions"))
                .and_then(|size| step::export_box_step(&output, size)),
        };
        let outcome = match result {
            Ok(()) => Outcome::new(
                scad_core::Verdict::Done,
                vec![format!("STEP {}", output.display())],
            ),
            Err(error)
                if error.kind() == std::io::ErrorKind::InvalidData
                    && error.to_string().starts_with("INCONCLUSIVE:") =>
            {
                Outcome::new(
                    scad_core::Verdict::Inconclusive("step-occt-failure".to_owned()),
                    vec![],
                )
                .with_stderr(vec![error.to_string()])
            }
            Err(error) if error.to_string().starts_with("NOT CHECKED:") => Outcome::new(
                scad_core::Verdict::Degraded("step-inconclusive".to_owned()),
                vec![],
            )
            .with_stderr(vec![error.to_string()]),
            Err(error) => Outcome::new(scad_core::Verdict::Usage(error.to_string()), vec![])
                .with_stderr(vec![format!("ERROR: {error}")]),
        };
        CliOutput::from_outcome(outcome, step::EXIT_MAP)
    }
}

#[cfg(test)]
mod tests {
    use super::ImportStep;
    use std::{fs, path::PathBuf};

    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn import_step_counts_each_declared_validation_property() {
        let scratch = Scratch(
            std::env::temp_dir().join(format!("scad-step-count-{}", scad_core::unique_suffix())),
        );
        fs::create_dir(&scratch.0).expect("create scratch directory");
        let step_path = scratch.0.join("box.step");
        let stl_path = scratch.0.join("box.stl");
        super::step::export_box_step(&step_path, [10.0, 10.0, 10.0]).expect("export box STEP");

        let mut source = fs::read_to_string(&step_path).expect("read box STEP");
        let data_end = source.rfind("ENDSEC;").expect("DATA ENDSEC");
        source.insert_str(
            data_end,
            "#900001=PROPERTY_DEFINITION('geometric validation property','volume',#1);\n\
             #900002=PROPERTY_DEFINITION_REPRESENTATION(#900001,#900003);\n\
             #900003=REPRESENTATION('volume',(#900004),#1);\n\
             #900004=MEASURE_REPRESENTATION_ITEM('volume',VOLUME_MEASURE(1000.));\n\
             #900005=PROPERTY_DEFINITION('geometric validation property','surface area',#1);\n\
             #900006=PROPERTY_DEFINITION_REPRESENTATION(#900005,#900007);\n\
             #900007=REPRESENTATION('surface area',(#900008),#1);\n\
             #900008=MEASURE_REPRESENTATION_ITEM('area',AREA_MEASURE(600.));\n\
             #900009=PROPERTY_DEFINITION('geometric validation property','centroid',#1);\n\
             #900010=PROPERTY_DEFINITION_REPRESENTATION(#900009,#900011);\n\
             #900011=REPRESENTATION('centroid',(#900012),#1);\n\
             #900012=CARTESIAN_POINT('',(5.,5.,5.));\n",
        );
        fs::write(&step_path, source).expect("write GVP declarations");

        let output = ImportStep {
            step: step_path,
            output: stl_path,
            json: false,
        }
        .run();

        assert_eq!(output.exit_code, 0, "{}", output.stderr);
        assert_eq!(output.verdict.name(), Some("PASS"));
        assert_eq!(output.verdict.checked(), Some(3));
    }
}
