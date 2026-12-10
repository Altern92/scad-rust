use crate::output::CliOutput;
use scad_checks::metrology::scan;
use serde_json::json;
use std::path::PathBuf;

#[derive(Debug, clap::Args)]
pub(crate) struct ScanInfo {
    file: PathBuf,
    #[arg(long, default_value_t = 1.0, value_parser = super::finite_arg)]
    units_mm_per_unit: f64,
    #[arg(long)]
    json: bool,
}

impl ScanInfo {
    // Exact comparison with the literal default 1.0 is intended: any other value was typed by the user.
    #[allow(clippy::float_cmp)]
    pub(crate) fn run(self) -> CliOutput {
        if self.units_mm_per_unit <= 0.0 {
            return usage("--units-mm-per-unit must be greater than zero".into());
        }
        match scan::load(&self.file) {
            Ok(_) if self.units_mm_per_unit != 1.0 && self.file.extension().is_some_and(|e| e.eq_ignore_ascii_case("e57")) => {
                usage("--units-mm-per-unit does not apply to E57: E57 coordinates are metres by the standard".into())
            }
            Ok(mut cloud) => {
                let unit_scale = if cloud.source_format == "E57" {
                    1000.0
                } else {
                    self.units_mm_per_unit
                };
                if cloud.source_format != "E57" {
                    let original_len = cloud.points.len();
                    cloud.points.retain_mut(|point| {
                        for coordinate in point.iter_mut() {
                            *coordinate *= unit_scale;
                        }
                        point.iter().all(|coordinate| coordinate.is_finite())
                    });
                    cloud.rejected_non_finite += (original_len - cloud.points.len()) as u64;
                }
                let (min, max) = bounds(&cloud.points);
                let data = json!({
                    "format": cloud.source_format,
                    "declared_count": cloud.declared_count,
                    "loaded_count": cloud.points.len(),
                    "rejected_non_finite": cloud.rejected_non_finite,
                    "invalid_e57_points": cloud.invalid_e57_points,
                    "bounding_box_mm": {"min": min, "max": max},
                    "normals_present": cloud.normals.is_some(),
                    "units_mm_per_unit": unit_scale,
                });
                let stdout = if self.json {
                    format!("{data:#}\n")
                } else {
                    format!(
                        "format: {}\ndeclared count: {}\nloaded count: {}\nrejected non-finite: {}\ninvalid (E57): {}\nbounding box (mm): min {:?}, max {:?}\nnormals present: {}\nunits mm per unit: {}\n",
                        cloud.source_format,
                        cloud
                            .declared_count
                            .map_or_else(|| "unknown".to_owned(), |n| n.to_string()),
                        cloud.points.len(),
                        cloud.rejected_non_finite,
                        cloud.invalid_e57_points,
                        min,
                        max,
                        if cloud.normals.is_some() { "yes" } else { "no" },
                        unit_scale,
                    )
                };
                CliOutput {
                    stdout,
                    exit_code: 0,
                    data: Some(data),
                    ..Default::default()
                }
            }
            Err(error) => usage(format!("scan-info: {error}")),
        }
    }
}

fn bounds(points: &[[f64; 3]]) -> ([f64; 3], [f64; 3]) {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for point in points {
        for axis in 0..3 {
            min[axis] = min[axis].min(point[axis]);
            max[axis] = max[axis].max(point[axis]);
        }
    }
    (min, max)
}

fn usage(message: String) -> CliOutput {
    CliOutput {
        stderr: format!("{message}\n"),
        exit_code: 4,
        ..Default::default()
    }
}
