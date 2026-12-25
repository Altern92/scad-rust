use crate::output::CliOutput;
use clap::Args;
use serde_json::json;
use std::path::PathBuf;

pub(crate) const EXIT_MAP: scad_core::ExitMap = scad_core::ExitMap {
    pass: 0,
    fail: 4,
    degraded: None,
    usage: 4,
    extra: &[],
};

#[derive(Debug, Args)]
pub(crate) struct Model {
    #[arg(long, default_value = ".")]
    project_dir: PathBuf,
    #[arg(long)]
    json: bool,
}

impl Model {
    pub(crate) fn run(self) -> CliOutput {
        match scad_checks::model::import(&self.project_dir, None) {
            Ok(model) => {
                let features = model
                    .features
                    .iter()
                    .map(|feature| {
                        let geometry = match &feature.geometry {
                            scad_core::model::FeatureGeometry::Hole { axis_point, axis_direction, diameter_mm, depth_mm, through } => json!({"axis_point_mm":axis_point,"axis_direction":axis_direction,"diameter_mm":diameter_mm,"depth_mm":depth_mm,"through":through}),
                            scad_core::model::FeatureGeometry::Plane { point, normal } => json!({"plane":{"point_mm":point,"normal":normal}}),
                            scad_core::model::FeatureGeometry::Axis { point, direction, radius_mm } => json!({"axis":{"point_mm":point,"direction":direction,"radius_mm":radius_mm}}),
                            scad_core::model::FeatureGeometry::Datum { name, reference } => json!({"name":name,"reference":reference}),
                        };
                        json!({
                            "id": feature.id.0,
                            "part": feature.part.0,
                            "body": feature.body.as_ref().map(|body| &body.0),
                            "kind": match feature.kind {
                                scad_core::model::FeatureKind::Hole => "Hole",
                                scad_core::model::FeatureKind::PlanarFace => "PlanarFace",
                                scad_core::model::FeatureKind::CylindricalFace => "CylindricalFace",
                                scad_core::model::FeatureKind::Datum => "Datum",
                            },
                            "origin": match feature.origin {
                                scad_core::model::FeatureOrigin::Declared => "Declared",
                                scad_core::model::FeatureOrigin::Discovered => "Discovered",
                                scad_core::model::FeatureOrigin::Imported => "Imported",
                            },
                            "origins": feature.origins.iter().map(|origin| match origin {
                                scad_core::model::FeatureOrigin::Declared => "Declared",
                                scad_core::model::FeatureOrigin::Discovered => "Discovered",
                                scad_core::model::FeatureOrigin::Imported => "Imported",
                            }).collect::<Vec<_>>(),
                            "geometry": geometry,
                            "discovered_geometry": feature.discovered_geometry.as_ref().map(|geometry| match geometry {
                                scad_core::model::FeatureGeometry::Hole { axis_point, axis_direction, diameter_mm, depth_mm, through } => json!({"axis_point_mm":axis_point,"axis_direction":axis_direction,"diameter_mm":diameter_mm,"depth_mm":depth_mm,"through":through}),
                                scad_core::model::FeatureGeometry::Plane { point, normal } => json!({"plane":{"point_mm":point,"normal":normal}}),
                                scad_core::model::FeatureGeometry::Axis { point, direction, radius_mm } => json!({"axis":{"point_mm":point,"direction":direction,"radius_mm":radius_mm}}),
                                scad_core::model::FeatureGeometry::Datum { name, reference } => json!({"name":name,"reference":reference}),
                            })
                        })
                    })
                    .collect::<Vec<_>>();
                let value = json!({"parts": model.parts.len(), "features": features});
                CliOutput {
                    stdout: if self.json {
                        value.to_string()
                    } else {
                        format!(
                            "{} part(s); {} feature(s)",
                            model.parts.len(),
                            features.len()
                        )
                    },
                    exit_code: 0,
                    verdict: (&scad_core::Verdict::Done).into(),
                    ..CliOutput::default()
                }
            }
            Err(error) => CliOutput {
                stderr: error,
                exit_code: 4,
                ..CliOutput::default()
            },
        }
    }
}
