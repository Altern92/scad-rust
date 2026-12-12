use crate::output::CliOutput;
use scad_checks::metrology::deviation;
use scad_checks::metrology::icp::{self, IcpOptions};
use scad_checks::metrology::scan;
use scad_core::record::{
    self, DerivedFrom, EvidenceClass, Geometry, Judged, Measured, Record, Sense,
};
use serde_json::json;
use sha2::{Digest, Sha256};

const MINIMUM_MATCH_FRACTION: f64 = 0.5;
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
                    "warnings": &cloud.warnings,
                    "units_mm_per_unit": unit_scale,
                });
                let stdout = if self.json {
                    format!("{data:#}\n")
                } else {
                    format!(
                        "format: {}\ndeclared count: {}\nloaded count: {}\nrejected non-finite: {}\ninvalid (E57): {}\nbounding box (mm): min {:?}, max {:?}\nnormals present: {}\n{}units mm per unit: {}\n",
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
                        cloud.warnings.iter().map(|warning| format!("warning: {warning}\n")).collect::<String>(),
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

fn diagonal(min: [f64; 3], max: [f64; 3]) -> f64 {
    (max[0] - min[0])
        .hypot(max[1] - min[1])
        .hypot(max[2] - min[2])
}

fn registration_verdict(failed: bool, weak_direction: bool, rejected_fraction: f64) -> Judged {
    if failed {
        Judged::Fail
    } else if weak_direction || rejected_fraction > 0.5 {
        Judged::Inconclusive
    } else {
        Judged::Pass
    }
}

fn usage(message: String) -> CliOutput {
    CliOutput {
        stderr: format!("{message}\n"),
        exit_code: 4,
        ..Default::default()
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct ScanRegister {
    #[arg(long)]
    scan: PathBuf,
    #[arg(long)]
    nominal: PathBuf,
    #[arg(long, default_value_t = 2.0, value_parser = super::positive_arg)]
    max_match_mm: f64,
    #[arg(long, default_value_t = 0.8, value_parser = super::finite_arg)]
    overlap_fraction: f64,
    #[arg(long, value_parser = super::finite_arg)]
    units_mm_per_unit: Option<f64>,
    #[arg(long)]
    json: bool,
}

#[derive(Debug, clap::Args)]
pub(crate) struct ScanDeviation {
    #[arg(long)]
    nominal: PathBuf,
    #[arg(long)]
    scan: PathBuf,
    #[arg(long)]
    transform: Option<PathBuf>,
    #[arg(long = "max-match-mm", alias = "max-match", value_parser = super::positive_arg)]
    max_match: f64,
    #[arg(long, required = true, value_parser = super::positive_arg)]
    tolerance_band: f64,
    #[arg(long, default_value_t = 1.0, value_parser = super::positive_arg)]
    sampling_radius: f64,
    #[arg(long, required = true)]
    out: PathBuf,
    #[arg(long)]
    json: bool,
}
impl ScanDeviation {
    pub(crate) fn run(self) -> CliOutput {
        let run = || -> Result<(deviation::DeviationStats, String), String> {
            let cloud = scan::load(&self.scan).map_err(|e| e.to_string())?;
            let mesh =
                scad_mesh::load(&self.nominal).map_err(|e| format!("invalid nominal STL: {e}"))?;
            let bytes = std::fs::read(&self.nominal)
                .map_err(|e| format!("cannot read nominal STL: {e}"))?;
            let hash = format!("{:x}", Sha256::digest(&bytes));
            let transform = if let Some(path) = &self.transform {
                let v: serde_json::Value = serde_json::from_slice(
                    &std::fs::read(path).map_err(|e| format!("cannot read transform: {e}"))?,
                )
                .map_err(|e| format!("invalid transform JSON: {e}"))?;
                let t = v.get("transform").unwrap_or(&v);
                icp::Transform {
                    rotation: serde_json::from_value(
                        t.get("rotation")
                            .cloned()
                            .ok_or("transform missing rotation")?,
                    )
                    .map_err(|e| e.to_string())?,
                    translation_mm: serde_json::from_value(
                        t.get("translation_mm")
                            .cloned()
                            .ok_or("transform missing translation_mm")?,
                    )
                    .map_err(|e| e.to_string())?,
                }
            } else {
                icp::Transform::IDENTITY
            };
            Ok((
                deviation::analyze(
                    &cloud,
                    &mesh,
                    transform,
                    self.max_match,
                    self.tolerance_band,
                    self.sampling_radius,
                )?,
                hash,
            ))
        };
        let (r, hash) = match run() {
            Ok(x) => x,
            Err(e) => return usage(format!("scan-deviation: {e}")),
        };
        let verdict = if r.points.iter().any(|p| p.flagged) {
            Judged::Fail
        } else if r.matched == 0
            || r.matched as f64 / (r.points.len() as f64) < MINIMUM_MATCH_FRACTION
        {
            Judged::Inconclusive
        } else {
            Judged::Pass
        };
        let mut record = Record::new(
            "metrology.deviation",
            "signed scan deviation map",
            env!("CARGO_PKG_VERSION"),
            verdict,
            EvidenceClass::Measured,
        );
        record.derived_from.geometry.push(Geometry {
            path: self.nominal.display().to_string(),
            sha256: Some(hash),
            repaired: false,
        });
        record.derived_from.solver = Some(
            "Parry BVH nearest triangle; angle-weighted pseudo-normal signed Euclidean distance"
                .into(),
        );
        record.assumptions.push(format!(
            "flag tolerance band: ±{} mm; nominal face coverage sampling radius: {} mm",
            self.tolerance_band, self.sampling_radius
        ));
        if let Some(warning) = &r.orientation_warning {
            record.assumptions.push(warning.clone());
        }
        let colour_range = r
            .points
            .iter()
            .filter_map(|p| p.deviation_mm)
            .map(f64::abs)
            .fold(0.0, f64::max)
            .max(self.tolerance_band);
        let mut ply = format!(
            "ply\nformat ascii 1.0\nelement vertex {}\nproperty double x\nproperty double y\nproperty double z\nproperty int face_id\nproperty double deviation_mm\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nend_header\n",
            r.points.len()
        );
        for p in &r.points {
            let d = p.deviation_mm.unwrap_or(0.0);
            let t = (d / colour_range).clamp(-1.0, 1.0);
            let rgb = if p.deviation_mm.is_none() {
                [115, 115, 115]
            } else if t >= 0.0 {
                [255, channel((1.0 - t) * 255.0), channel((1.0 - t) * 255.0)]
            } else {
                [channel((1.0 + t) * 255.0), channel((1.0 + t) * 255.0), 255]
            };
            let face_id = match p.face_id {
                Some(face) => match i32::try_from(face) {
                    Ok(face_id) => face_id,
                    Err(_) => return usage("nominal face id exceeds PLY int range".into()),
                },
                None => -1,
            };
            ply.push_str(&format!(
                "{:.9} {:.9} {:.9} {} {:.9} {} {} {}\n",
                p.point[0], p.point[1], p.point[2], face_id, d, rgb[0], rgb[1], rgb[2]
            ));
        }
        if let Err(e) = std::fs::write(&self.out, ply.as_bytes()) {
            return usage(format!("cannot write deviation PLY: {e}"));
        }
        let ply_hash = format!("{:x}", Sha256::digest(ply.as_bytes()));
        let clusters = r.clusters.iter().map(|c| serde_json::json!({"point_count":c.point_count,"area_mm2":c.area_mm2,"peak_deviation_mm":c.peak_deviation_mm})).collect::<Vec<_>>();
        record
            .assumptions
            .push("population standard deviation; nearest-rank percentiles".into());
        record.resolve = serde_json::json!({"matched":r.matched,"unmatched":r.unmatched,"minimum_match_fraction":MINIMUM_MATCH_FRACTION,"mean_mm":r.mean_mm,"std_mm":r.std_mm,"min_mm":r.min_mm,"max_mm":r.max_mm,"p1_mm":r.percentiles_mm[0],"p5_mm":r.percentiles_mm[1],"p50_mm":r.percentiles_mm[2],"p95_mm":r.percentiles_mm[3],"p99_mm":r.percentiles_mm[4],"uncovered_area_mm2":r.uncovered_area_mm2,"uncovered_percent":r.uncovered_percent,"warnings":r.orientation_warning,"clusters":clusters,"sidecar":{"path":self.out,"sha256":ply_hash},"colour_scale":{"min_mm":-colour_range,"max_mm":colour_range,"tolerance_mm":self.tolerance_band}});
        let mut records = Vec::new();
        if let Err(e) = record::push(&record, &mut records) {
            return usage(e);
        }
        let data = record.resolve.clone();
        let stdout = if self.json {
            format!("{data:#}\n")
        } else {
            format!(
                "matched: {}\nunmatched: {}\nminimum match fraction: 0.500\nmean/std: {:?} / {:?} mm\nmin/max: {:?} / {:?} mm\nP1/P5/P50/P95/P99: {:?}\nuncovered nominal area: {:.6} mm² ({:.3}%)\nflagged points: {}\nflagged clusters: {:?}\nwarning: {:?}\n",
                r.matched,
                r.unmatched,
                r.mean_mm,
                r.std_mm,
                r.min_mm,
                r.max_mm,
                r.percentiles_mm,
                r.uncovered_area_mm2,
                r.uncovered_percent,
                r.points.iter().filter(|p| p.flagged).count(),
                r.clusters,
                r.orientation_warning
            )
        };
        CliOutput {
            stdout,
            exit_code: match verdict {
                Judged::Fail => 3,
                Judged::Inconclusive => 5,
                _ => 0,
            },
            verdict: Some(match verdict {
                Judged::Fail => "FAIL",
                Judged::Inconclusive => "INCONCLUSIVE",
                _ => "PASS",
            }),
            records,
            data: Some(data),
            ..Default::default()
        }
    }
}

fn channel(value: f64) -> u8 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    {
        value.round().clamp(0.0, 255.0) as u8
    }
}

impl ScanRegister {
    pub(crate) fn run(self) -> CliOutput {
        let run =
            || -> Result<(icp::IcpResult, String, scan::PointCloud, f64, f64, f64), String> {
                let mut cloud = scan::load(&self.scan).map_err(|e| e.to_string())?;
                if self.units_mm_per_unit.is_some() && cloud.source_format == "E57" {
                    return Err("--units-mm-per-unit does not apply to E57: E57 coordinates are metres by the standard".into());
                }
                let unit_scale = if cloud.source_format == "E57" {
                    1000.0
                } else {
                    self.units_mm_per_unit.unwrap_or(1.0)
                };
                if unit_scale <= 0.0 {
                    return Err("--units-mm-per-unit must be greater than zero".into());
                }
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
                let mesh = scad_mesh::load(&self.nominal)
                    .map_err(|e| format!("invalid nominal STL: {e}"))?;
                let (scan_min, scan_max) = bounds(&cloud.points);
                let scan_diagonal = diagonal(scan_min, scan_max);
                let (nominal_min, nominal_max) = bounds(&mesh.vertices);
                let nominal_diagonal = diagonal(nominal_min, nominal_max);
                if !scan_diagonal.is_finite()
                    || !nominal_diagonal.is_finite()
                    || nominal_diagonal <= 0.0
                {
                    return Err(
                        "scan or nominal bounding-box diagonal is not finite and positive".into(),
                    );
                }
                let ratio = scan_diagonal / nominal_diagonal;
                if !(0.5..=2.0).contains(&ratio) {
                    return Err(format!(
                        "scan bounding-box diagonal is {scan_diagonal:.6} mm; nominal bounding-box diagonal is {nominal_diagonal:.6} mm (ratio {ratio:.6}). Check units and set --units-mm-per-unit if needed"
                    ));
                }
                let bytes = std::fs::read(&self.nominal)
                    .map_err(|e| format!("cannot read nominal STL: {e}"))?;
                let hash = format!("{:x}", Sha256::digest(&bytes));
                let result = icp::register(
                    &cloud,
                    &mesh,
                    &IcpOptions {
                        max_match_mm: self.max_match_mm,
                        overlap_fraction: self.overlap_fraction,
                        ..Default::default()
                    },
                )?;
                Ok((
                    result,
                    hash,
                    cloud,
                    unit_scale,
                    scan_diagonal,
                    nominal_diagonal,
                ))
            };
        let (result, hash, cloud, unit_scale, scan_diagonal, nominal_diagonal) = match run() {
            Ok(v) => v,
            Err(e) => return usage(format!("scan-register: {e}")),
        };
        let declared_count = cloud.declared_count;
        let loaded_count = cloud.points.len() as u64;
        let rejected_count = cloud.rejected_non_finite + cloud.invalid_e57_points;
        let denominator = declared_count.unwrap_or(loaded_count + rejected_count);
        let reported_declared_count = denominator;
        let rejected_fraction = if denominator == 0 {
            1.0
        } else {
            rejected_count as f64 / denominator as f64
        };
        let verdict =
            registration_verdict(false, result.weak_direction.is_some(), rejected_fraction);
        let mut record = Record::new(
            "metrology.icp",
            "point-to-plane ICP registration",
            env!("CARGO_PKG_VERSION"),
            verdict,
            EvidenceClass::Measured,
        );
        record.measured = Some(Measured {
            value: result.rms_mm,
            unit: "mm RMS".into(),
            uncertainty: None,
            limit: self.max_match_mm,
            sense: Sense::AtMost,
        });
        record.derived_from = DerivedFrom {
            geometry: vec![Geometry {
                path: self.nominal.display().to_string(),
                sha256: Some(hash),
                repaired: false,
            }],
            solver: Some("point-to-plane ICP; faer SVD".into()),
            ..Default::default()
        };
        record.assumptions.push(format!(
            "trimmed overlap fraction: {}; units: {unit_scale} mm per input unit",
            self.overlap_fraction
        ));
        record.assumptions.push(format!(
            "scan bounding-box diagonal: {scan_diagonal:.6} mm; nominal: {nominal_diagonal:.6} mm"
        ));
        record.resolve = json!({
            "verdict": verdict.as_str(),
            "rms_mm": result.rms_mm,
            "overlap_fraction": result.overlap_fraction,
            "matched_points": result.matched_points,
            "unmatched_points": result.unmatched_points,
            "iterations": result.iterations,
            "converged": result.converged,
            "condition_number": result.condition_number,
            "condition_limit": icp::DEGENERACY_CONDITION_LIMIT,
            "degenerate_direction": result.weak_direction,
            "units_mm_per_unit": unit_scale,
            "scan_bbox_diagonal_mm": scan_diagonal,
            "nominal_bbox_diagonal_mm": nominal_diagonal,
            "declared_count": reported_declared_count,
            "loaded_count": loaded_count,
            "rejected_non_finite": cloud.rejected_non_finite,
            "invalid_e57_points": cloud.invalid_e57_points,
            "rejected_fraction": rejected_fraction,
            "transform": {
                "rotation": result.transform.rotation,
                "translation_mm": result.transform.translation_mm,
            },
        });
        let mut records = Vec::new();
        if let Err(e) = record::push(&record, &mut records) {
            return usage(e);
        }
        let data = record.resolve.clone();
        let stdout = if self.json {
            format!("{data:#}\n")
        } else {
            let r = result.transform.rotation;
            format!(
                "declared points: {}\nloaded points: {}\nrejected non-finite: {}\ninvalid E57 points: {}\nunits mm per unit: {}\nscan bounding-box diagonal: {:.6} mm\nconverged: {} after {} iterations\nRMS: {:.6} mm\noverlap: {:.1}% ({} matched, {} unmatched)\n\
                 condition number: {:.3e} (limit {:.0e})\n\
                 transform (scan -> nominal, mm):\n  [{:.9} {:.9} {:.9} | {:.6}]\n  [{:.9} {:.9} {:.9} | {:.6}]\n  [{:.9} {:.9} {:.9} | {:.6}]\n{}",
                reported_declared_count,
                loaded_count,
                cloud.rejected_non_finite,
                cloud.invalid_e57_points,
                unit_scale,
                scan_diagonal,
                result.converged,
                result.iterations,
                result.rms_mm,
                result.overlap_fraction * 100.,
                result.matched_points,
                result.unmatched_points,
                result.condition_number,
                icp::DEGENERACY_CONDITION_LIMIT,
                r[0][0],
                r[0][1],
                r[0][2],
                result.transform.translation_mm[0],
                r[1][0],
                r[1][1],
                r[1][2],
                result.transform.translation_mm[1],
                r[2][0],
                r[2][1],
                r[2][2],
                result.transform.translation_mm[2],
                match (result.weak_direction, verdict) {
                    (_, Judged::Fail) => "FAIL: registration failed\n".to_owned(),
                    (_, Judged::Inconclusive) if rejected_fraction > 0.5 => format!(
                        "INCONCLUSIVE: rejected point fraction {:.1}% exceeds 50%\n",
                        rejected_fraction * 100.0
                    ),
                    (Some(v), Judged::Inconclusive) => format!(
                        "INCONCLUSIVE: unobservable direction (rot x/y/z rad, trans x/y/z mm) {v:?}\n"
                    ),
                    (_, Judged::Pass) =>
                        "PASS: registration converged and is well conditioned\n".into(),
                    (None, Judged::Inconclusive) => "INCONCLUSIVE\n".into(),
                    (_, other) => format!("{}\n", other.as_str()),
                }
            )
        };
        CliOutput {
            stdout,
            exit_code: if verdict == Judged::Inconclusive {
                5
            } else {
                0
            },
            verdict: Some(if verdict == Judged::Inconclusive {
                "INCONCLUSIVE"
            } else {
                "PASS"
            }),
            records,
            data: Some(data),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod scan_register_tests {
    use super::{Judged, registration_verdict};

    #[test]
    fn registration_failure_takes_precedence_over_dropped_point_inconclusive() {
        assert_eq!(registration_verdict(true, false, 0.9), Judged::Fail);
    }
}
