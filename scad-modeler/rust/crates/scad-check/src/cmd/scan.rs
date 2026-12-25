use crate::output::CliOutput;
use scad_checks::metrology::deviation;
use scad_checks::metrology::icp::{self, IcpOptions};
use scad_checks::metrology::scan;
use scad_core::record::{
    self, DerivedFrom, EvidenceClass, Geometry, Judged, Measured, Record, Sense,
};
use scad_core::{Checked, Verdict};
use serde_json::json;
use sha2::{Digest, Sha256};

const MINIMUM_MATCH_FRACTION: f64 = 0.5;
const STL_COARSE_START_POINTS: usize = 5_000;
const DEFAULT_MAX_UNCOVERED_PERCENT: f64 = 1.0;
const MAX_REJECTED_SCAN_PERCENT: f64 = 1.0;
const MAX_REGISTRATION_UNMATCHED_PERCENT: f64 = 5.0;
const REGISTRATION_COMPARISON_COUNT: usize = 3; // observable direction, unmatched share, rejected share

fn scan_envelope_mapping(judged: Judged, count: usize) -> (Verdict, i32) {
    match judged {
        Judged::Pass => (
            Checked::new(count).map_or(Verdict::Done, Verdict::Passed),
            0,
        ),
        Judged::Fail => (Verdict::Fail, 3),
        Judged::Inconclusive | Judged::NotApplicable | Judged::Skipped | Judged::Advisory => (
            Verdict::Inconclusive("scan comparison was not decisive".into()),
            5,
        ),
    }
}

use std::{
    io::{BufWriter, Read, Write},
    path::PathBuf,
};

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
                let source_hash = match hash_file(&self.file) {
                    Ok(hash) => hash,
                    Err(error) => return usage(format!("scan-info: cannot hash input: {error}")),
                };
                let mut record = Record::new(
                    "metrology.scan_ingest",
                    "scan point-cloud ingest",
                    env!("CARGO_PKG_VERSION"),
                    Judged::Pass,
                    EvidenceClass::Measured,
                );
                record.derived_from.geometry.push(Geometry {
                    path: self.file.display().to_string(),
                    sha256: Some(source_hash),
                    repaired: false,
                });
                record.resolve = data.clone();
                let mut records = Vec::new();
                if let Err(error) = record::push(&record, &mut records) {
                    return usage(error);
                }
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
                    verdict: (&scad_core::Verdict::Done).into(),
                    records,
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

fn stl_registration_sample(cloud: &scan::PointCloud) -> scan::PointCloud {
    let stride = cloud.points.len().div_ceil(STL_COARSE_START_POINTS);
    scan::PointCloud {
        points: cloud.points.iter().step_by(stride).copied().collect(),
        normals: None,
        source_format: cloud.source_format,
        declared_count: cloud.declared_count,
        rejected_non_finite: cloud.rejected_non_finite,
        invalid_e57_points: cloud.invalid_e57_points,
        warnings: cloud.warnings.clone(),
    }
}

fn sample_cloud_points(cloud: &mut scan::PointCloud, maximum: usize) {
    if cloud.points.len() <= maximum {
        return;
    }
    let stride = cloud.points.len().div_ceil(maximum);
    let mut index = 0;
    cloud.points.retain(|_| {
        let keep = index % stride == 0;
        index += 1;
        keep
    });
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

fn rejected_share(loaded: usize, rejected: u64) -> f64 {
    let total = loaded as u64 + rejected;
    if total == 0 {
        0.0
    } else {
        rejected as f64 / total as f64
    }
}

fn usage(message: String) -> CliOutput {
    CliOutput {
        stderr: format!("{message}\n"),
        exit_code: 4,
        ..Default::default()
    }
}

fn hash_file(path: &std::path::Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|error| error.to_string())?;
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let count = file.read(&mut buffer).map_err(|error| error.to_string())?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    Ok(format!("{:x}", hasher.finalize()))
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

type ScanRegistration = (
    icp::IcpResult,
    String,
    String,
    scan::PointCloud,
    f64,
    f64,
    f64,
);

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
    /// Deterministically sample at most this many scan points for deviation analysis.
    #[arg(long)]
    sample_points: Option<usize>,
    /// Maximum nominal surface area that may be uncovered before the result is inconclusive.
    #[arg(long, default_value_t = DEFAULT_MAX_UNCOVERED_PERCENT, value_parser = super::finite_arg)]
    max_uncovered_percent: f64,
    #[arg(long, required = true)]
    out: PathBuf,
    #[arg(long)]
    json: bool,
}

type DeviationRun = (
    deviation::DeviationStats,
    String,
    String,
    usize,
    u64,
    u64,
    bool,
);

impl ScanDeviation {
    pub(crate) fn run(self) -> CliOutput {
        if self.max_match <= self.tolerance_band {
            return usage("--max-match-mm must be greater than --tolerance-band".into());
        }
        if self.sample_points == Some(0) {
            return usage("--sample-points must be greater than zero".into());
        }
        if !(0.0..=100.0).contains(&self.max_uncovered_percent) {
            return usage("--max-uncovered-percent must be in [0, 100]".into());
        }
        let run = || -> Result<DeviationRun, String> {
            let mut cloud = scan::load(&self.scan).map_err(|e| e.to_string())?;
            let loaded_points = cloud.points.len();
            let rejected_count = cloud.rejected_non_finite + cloud.invalid_e57_points;
            let rejected_non_finite = cloud.rejected_non_finite;
            if let Some(max_points) = self.sample_points {
                sample_cloud_points(&mut cloud, max_points);
            }
            let mesh =
                scad_mesh::load(&self.nominal).map_err(|e| format!("invalid nominal STL: {e}"))?;
            let hash =
                hash_file(&self.nominal).map_err(|e| format!("cannot hash nominal STL: {e}"))?;
            let scan_hash =
                hash_file(&self.scan).map_err(|e| format!("cannot hash scan input: {e}"))?;
            let mut registration_pass = true;
            let transform = if let Some(path) = &self.transform {
                let v: serde_json::Value = serde_json::from_slice(
                    &std::fs::read(path).map_err(|e| format!("cannot read transform: {e}"))?,
                )
                .map_err(|e| format!("invalid transform JSON: {e}"))?;
                let t = v
                    .pointer("/records/0/resolve/transform")
                    .or_else(|| v.get("transform"))
                    .unwrap_or(&v);
                if let Some(verdict) = v
                    .get("verdict")
                    .and_then(serde_json::Value::as_str)
                    .or_else(|| {
                        v.pointer("/records/0/verdict")
                            .and_then(serde_json::Value::as_str)
                    })
                {
                    registration_pass = verdict == "PASS";
                }
                if let Some(hashes) = v
                    .pointer("/records/0/derived_from/geometry")
                    .and_then(serde_json::Value::as_array)
                {
                    for (index, expected) in [(0, &hash), (1, &scan_hash)] {
                        if let Some(actual) = hashes
                            .get(index)
                            .and_then(|g| g.get("sha256"))
                            .and_then(serde_json::Value::as_str)
                        {
                            if actual != expected {
                                return Err(format!(
                                    "transform {name} hash does not match the supplied file",
                                    name = if index == 0 { "nominal" } else { "scan" }
                                ));
                            }
                        } else {
                            eprintln!(
                                "NOTE: transform file has no {} hash to verify",
                                if index == 0 { "nominal" } else { "scan" }
                            );
                        }
                    }
                } else {
                    eprintln!("NOTE: transform file has no input hashes to verify");
                }
                let transform = icp::Transform {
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
                };
                let gram = std::array::from_fn::<_, 3, _>(|i| {
                    std::array::from_fn::<_, 3, _>(|j| {
                        (0..3)
                            .map(|k| transform.rotation[k][i] * transform.rotation[k][j])
                            .sum::<f64>()
                    })
                });
                let max_error = (0..3)
                    .flat_map(|i| (0..3).map(move |j| (i, j)))
                    .map(|(i, j)| (gram[i][j] - if i == j { 1.0 } else { 0.0 }).abs())
                    .fold(0.0, f64::max);
                let m = transform.rotation;
                let determinant = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
                    - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
                    + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
                if max_error > 1e-6 || determinant <= 0.0 {
                    return Err("transform rotation must be a proper rotation (max |R^T R - I| <= 1e-6 and determinant > 0)".into());
                }
                transform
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
                scan_hash,
                loaded_points,
                rejected_non_finite,
                rejected_count,
                registration_pass,
            ))
        };
        let (
            r,
            hash,
            scan_hash,
            loaded_points,
            rejected_non_finite,
            rejected_count,
            registration_pass,
        ) = match run() {
            Ok(x) => x,
            Err(e) => return usage(format!("scan-deviation: {e}")),
        };
        let verdict = if r.points.iter().any(|p| p.flagged) {
            Judged::Fail
        } else if r.unmatched > 0
            || r.matched == 0
            || r.matched as f64 / (r.points.len() as f64) < MINIMUM_MATCH_FRACTION
            || r.uncovered_percent > self.max_uncovered_percent
            || rejected_share(loaded_points, rejected_count) > MAX_REJECTED_SCAN_PERCENT / 100.0
            || !registration_pass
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
            if r.points.len() < loaded_points {
                EvidenceClass::Sampled
            } else {
                EvidenceClass::Measured
            },
        );
        record.derived_from.geometry.extend([
            Geometry {
                path: self.nominal.display().to_string(),
                sha256: Some(hash),
                repaired: false,
            },
            Geometry {
                path: self.scan.display().to_string(),
                sha256: Some(scan_hash),
                repaired: false,
            },
        ]);
        record.derived_from.solver = Some(
            "Parry BVH nearest triangle; angle-weighted pseudo-normal signed Euclidean distance"
                .into(),
        );
        record.assumptions.push(format!(
            "flag tolerance band: ±{} mm; nominal face coverage sampling radius: {} mm; maximum uncovered area: {}%",
            self.tolerance_band, self.sampling_radius, self.max_uncovered_percent
        ));
        if r.points.len() < loaded_points {
            record.assumptions.push(format!(
                "deterministic scan point sample: {} of {} unique input vertices",
                r.points.len(),
                loaded_points
            ));
        }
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
        let file = match std::fs::File::create(&self.out) {
            Ok(file) => file,
            Err(error) => return usage(format!("cannot write deviation PLY: {error}")),
        };
        let mut ply = BufWriter::new(file);
        if let Err(error) = writeln!(
            ply,
            "ply\nformat ascii 1.0\nelement vertex {}\nproperty double x\nproperty double y\nproperty double z\nproperty int face_id\nproperty double deviation_mm\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nend_header",
            r.points.len()
        ) {
            return usage(format!("cannot write deviation PLY: {error}"));
        }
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
            if let Err(error) = writeln!(
                ply,
                "{:.9} {:.9} {:.9} {} {:.9} {} {} {}",
                p.point[0], p.point[1], p.point[2], face_id, d, rgb[0], rgb[1], rgb[2]
            ) {
                return usage(format!("cannot write deviation PLY: {error}"));
            }
        }
        if let Err(error) = ply.flush() {
            return usage(format!("cannot flush deviation PLY: {error}"));
        }
        drop(ply);
        let ply_hash = match hash_file(&self.out) {
            Ok(hash) => hash,
            Err(error) => return usage(format!("cannot hash deviation PLY: {error}")),
        };
        let clusters = r.clusters.iter().map(|c| serde_json::json!({"point_count":c.point_count,"area_mm2":c.area_mm2,"peak_deviation_mm":c.peak_deviation_mm})).collect::<Vec<_>>();
        record
            .assumptions
            .push("population standard deviation; nearest-rank percentiles".into());
        record.resolve = serde_json::json!({"matched":r.matched,"unmatched":r.unmatched,"loaded_points":loaded_points,"rejected_non_finite":rejected_non_finite,"max_uncovered_percent":self.max_uncovered_percent,"analyzed_points":r.points.len(),"sampling_resolution":{"sample_count":r.points.len(),"unit":"points","population_count":loaded_points},"minimum_match_fraction":MINIMUM_MATCH_FRACTION,"mean_mm":r.mean_mm,"std_mm":r.std_mm,"min_mm":r.min_mm,"max_mm":r.max_mm,"p1_mm":r.percentiles_mm[0],"p5_mm":r.percentiles_mm[1],"p50_mm":r.percentiles_mm[2],"p95_mm":r.percentiles_mm[3],"p99_mm":r.percentiles_mm[4],"uncovered_area_mm2":r.uncovered_area_mm2,"uncovered_percent":r.uncovered_percent,"warnings":r.orientation_warning,"clusters":clusters,"sidecar":{"path":self.out,"sha256":ply_hash},"colour_scale":{"min_mm":-colour_range,"max_mm":colour_range,"tolerance_mm":self.tolerance_band}});
        let mut records = Vec::new();
        if let Err(e) = record::push(&record, &mut records) {
            return usage(e);
        }
        let data = record.resolve.clone();
        let stdout = if self.json {
            format!("{data:#}\n")
        } else {
            format!(
                "matched: {}\nunmatched: {}\nminimum match fraction: 0.500\nmean/std: {:?} / {:?} mm\nmin/max: {:?} / {:?} mm\nP1/P5/P50/P95/P99: {:?}\nuncovered nominal area: {:.6} mm² ({:.3}%)\n{}flagged points: {}\nflagged clusters: {:?}\nwarning: {:?}\n",
                r.matched,
                r.unmatched,
                r.mean_mm,
                r.std_mm,
                r.min_mm,
                r.max_mm,
                r.percentiles_mm,
                r.uncovered_area_mm2,
                r.uncovered_percent,
                if verdict == Judged::Inconclusive
                    && r.uncovered_percent > self.max_uncovered_percent
                {
                    format!(
                        "INCONCLUSIVE: uncovered nominal area {:.3}% exceeds --max-uncovered-percent {:.3}%\n",
                        r.uncovered_percent, self.max_uncovered_percent
                    )
                } else {
                    String::new()
                },
                r.points.iter().filter(|p| p.flagged).count(),
                r.clusters,
                r.orientation_warning
            )
        };
        let comparison_count = r.matched;
        let (semantic_verdict, exit_code) = scan_envelope_mapping(verdict, comparison_count);
        CliOutput {
            stdout,
            exit_code,
            verdict: (&semantic_verdict).into(),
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
        let run = || -> Result<ScanRegistration, String> {
            let mut cloud = scan::load(&self.scan).map_err(|e| e.to_string())?;
            let scan_hash =
                hash_file(&self.scan).map_err(|e| format!("cannot hash scan input: {e}"))?;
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
            let mesh =
                scad_mesh::load(&self.nominal).map_err(|e| format!("invalid nominal STL: {e}"))?;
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
            let hash =
                hash_file(&self.nominal).map_err(|e| format!("cannot hash nominal STL: {e}"))?;
            let base_options = IcpOptions {
                max_match_mm: self.max_match_mm,
                overlap_fraction: self.overlap_fraction,
                ..Default::default()
            };
            let result = if cloud.source_format == "STL" {
                let coarse = stl_registration_sample(&cloud);
                let start = icp::register(
                    &coarse,
                    &mesh,
                    &IcpOptions {
                        multi_start: true,
                        ..base_options.clone()
                    },
                )?;
                icp::register(
                    &cloud,
                    &mesh,
                    &IcpOptions {
                        initial: Some(start.transform),
                        ..base_options.clone()
                    },
                )?
            } else {
                icp::register(&cloud, &mesh, &base_options)?
            };
            Ok((
                result,
                hash,
                scan_hash,
                cloud,
                unit_scale,
                scan_diagonal,
                nominal_diagonal,
            ))
        };
        let (result, hash, scan_hash, cloud, unit_scale, scan_diagonal, nominal_diagonal) =
            match run() {
                Ok(v) => v,
                Err(e)
                    if e.starts_with("ICP did not converge:")
                        && !self
                            .scan
                            .extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("xyz")) =>
                {
                    let nominal_hash = match hash_file(&self.nominal) {
                        Ok(hash) => hash,
                        Err(error) => {
                            return usage(format!(
                                "scan-register: cannot hash nominal STL: {error}"
                            ));
                        }
                    };
                    let scan_hash = match hash_file(&self.scan) {
                        Ok(hash) => hash,
                        Err(error) => {
                            return usage(format!(
                                "scan-register: cannot hash scan input: {error}"
                            ));
                        }
                    };
                    let mut record = Record::new(
                        "metrology.icp",
                        "point-to-plane ICP registration",
                        env!("CARGO_PKG_VERSION"),
                        Judged::Inconclusive,
                        EvidenceClass::Measured,
                    );
                    record.derived_from.geometry.extend([
                        Geometry {
                            path: self.nominal.display().to_string(),
                            sha256: Some(nominal_hash),
                            repaired: false,
                        },
                        Geometry {
                            path: self.scan.display().to_string(),
                            sha256: Some(scan_hash),
                            repaired: false,
                        },
                    ]);
                    record.derived_from.solver =
                        Some("point-to-plane ICP; bounding-box/principal-axis multi-start".into());
                    record.assumptions.push(e.clone());
                    record.resolve = json!({"verdict":"INCONCLUSIVE", "converged":false, "diagnostic":e, "coarse_start":true});
                    let mut records = Vec::new();
                    if let Err(error) = record::push(&record, &mut records) {
                        return usage(error);
                    }
                    return CliOutput {
                        stdout: format!("INCONCLUSIVE: {e}\n"),
                        exit_code: 5,
                        verdict: (&Verdict::Inconclusive(e.clone())).into(),
                        records,
                        data: Some(record.resolve),
                        ..Default::default()
                    };
                }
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
        let unresolved_direction = result.weak_direction.is_some();
        let verdict = registration_verdict(
            false,
            unresolved_direction
                || result.unmatched_points as f64 / loaded_count.max(1) as f64
                    > MAX_REGISTRATION_UNMATCHED_PERCENT / 100.0,
            rejected_fraction,
        );
        let mut record = Record::new(
            "metrology.icp",
            "point-to-plane ICP registration",
            env!("CARGO_PKG_VERSION"),
            verdict,
            EvidenceClass::Measured,
        );
        record.measured = Some(Measured {
            value: result.rms_mm,
            unit: "mm".into(),
            uncertainty: None,
            limit: self.max_match_mm,
            sense: Sense::AtMost,
        });
        record.derived_from = DerivedFrom {
            geometry: vec![
                Geometry {
                    path: self.nominal.display().to_string(),
                    sha256: Some(hash),
                    repaired: false,
                },
                Geometry {
                    path: self.scan.display().to_string(),
                    sha256: Some(scan_hash),
                    repaired: false,
                },
            ],
            solver: Some(
                "point-to-plane ICP; faer SVD; STL bounding-box/principal-axis multi-start".into(),
            ),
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
            "coarse_start": cloud.source_format == "STL",
            "degenerate_direction": result.weak_direction,
            "units_mm_per_unit": unit_scale,
            "scan_bbox_diagonal_mm": scan_diagonal,
            "nominal_bbox_diagonal_mm": nominal_diagonal,
            "declared_count": reported_declared_count,
            "loaded_count": loaded_count,
            "rejected_non_finite": cloud.rejected_non_finite,
            "invalid_e57_points": cloud.invalid_e57_points,
            "rejected_fraction": rejected_fraction,
            "unmatched_percent": result.unmatched_points as f64 / loaded_count.max(1) as f64 * 100.0,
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
                    (_, Judged::Inconclusive)
                        if result.unmatched_points as f64 / loaded_count.max(1) as f64
                            > MAX_REGISTRATION_UNMATCHED_PERCENT / 100.0 =>
                        format!(
                            "INCONCLUSIVE: unmatched point share {:.1}% exceeds {:.1}%\n",
                            result.unmatched_points as f64 / loaded_count.max(1) as f64 * 100.0,
                            MAX_REGISTRATION_UNMATCHED_PERCENT
                        ),
                    (_, Judged::Pass) =>
                        "PASS: registration converged and is well conditioned\n".into(),
                    (None, Judged::Inconclusive) => "INCONCLUSIVE\n".into(),
                    (_, other) => format!("{}\n", other.as_str()),
                }
            )
        };
        let (semantic_verdict, exit_code) =
            scan_envelope_mapping(verdict, REGISTRATION_COMPARISON_COUNT);
        CliOutput {
            stdout,
            exit_code,
            verdict: (&semantic_verdict).into(),
            records,
            data: Some(data),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod scan_register_tests {
    use super::{
        Judged, registration_verdict, rejected_share, sample_cloud_points, scan,
        scan_envelope_mapping, stl_registration_sample,
    };

    #[test]
    fn failed_judgment_maps_to_fail_and_exit_three() {
        let (verdict, code) = scan_envelope_mapping(Judged::Fail, 3);
        assert_eq!(verdict, scad_core::Verdict::Fail);
        assert_eq!(code, 3);
        assert_eq!(
            crate::output::VerdictName::from(&verdict).name(),
            Some("FAIL")
        );
    }

    #[test]
    fn scan_deviation_counts_the_points_compared_by_the_command() {
        use scad_mesh::{Mesh, write_stl};
        use std::fs;

        let dir = std::env::temp_dir().join(format!("scan-count-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let nominal = dir.join("nominal.stl");
        let scan_path = dir.join("scan.xyz");
        let out = dir.join("deviation.ply");
        let mesh = Mesh {
            vertices: vec![[0., 0., 0.], [10., 0., 0.], [0., 10., 0.]],
            faces: vec![[0, 1, 2]],
        };
        write_stl(&mut fs::File::create(&nominal).unwrap(), &mesh).unwrap();
        fs::write(&scan_path, "1 1 0\n2 1 0\n1 2 0\n").unwrap();

        let output = super::ScanDeviation {
            nominal,
            scan: scan_path,
            transform: None,
            max_match: 2.0,
            tolerance_band: 1.0,
            sampling_radius: 1.0,
            sample_points: None,
            max_uncovered_percent: 100.0,
            out,
            json: false,
        }
        .run();
        assert_eq!(output.exit_code, 0, "{}", output.stderr);
        assert_eq!(
            output.verdict,
            (&scad_core::Verdict::Passed(scad_core::Checked::new(3).unwrap())).into()
        );
        assert_eq!(output.verdict.checked(), Some(3));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn registration_failure_takes_precedence_over_dropped_point_inconclusive() {
        assert_eq!(registration_verdict(true, false, 0.9), Judged::Fail);
    }

    #[test]
    fn registration_with_an_unobservable_translation_is_inconclusive() {
        assert_eq!(registration_verdict(false, true, 0.0), Judged::Inconclusive);
        assert_eq!(registration_verdict(false, false, 0.0), Judged::Pass);
    }

    #[test]
    fn scan_deviation_rejected_share_includes_all_rejected_points() {
        assert!(rejected_share(99, 2) > 0.01);
        assert!(rejected_share(100, 1) <= 0.01);
        assert_eq!(rejected_share(0, 0), 0.0);
    }

    #[test]
    fn stl_registration_uses_bounded_deterministic_sample() {
        let cloud = scan::PointCloud {
            points: (0..10_000)
                .map(|index| [f64::from(index), 0.0, 0.0])
                .collect(),
            normals: None,
            source_format: "STL",
            declared_count: Some(30_000),
            rejected_non_finite: 0,
            invalid_e57_points: 0,
            warnings: Vec::new(),
        };
        let sample = stl_registration_sample(&cloud);
        assert_eq!(sample.points.len(), 5_000);
        assert_eq!(sample.points.first(), Some(&[0.0, 0.0, 0.0]));
        assert_eq!(sample.points.last(), Some(&[9_998.0, 0.0, 0.0]));
        assert_eq!(sample.declared_count, cloud.declared_count);
    }

    #[test]
    #[allow(clippy::float_cmp)] // These test coordinates are integral f64 values by construction.
    fn deviation_sampling_obeys_requested_limit_and_preserves_a_bad_point() {
        let mut cloud = scan::PointCloud {
            points: (0..10_001)
                .map(|index| [f64::from(index), 0.0, 0.0])
                .collect(),
            normals: None,
            source_format: "STL",
            declared_count: Some(30_003),
            rejected_non_finite: 0,
            invalid_e57_points: 0,
            warnings: Vec::new(),
        };
        sample_cloud_points(&mut cloud, 5_000);
        assert_eq!(cloud.points.len(), 3_334);
        assert!(cloud.points.iter().any(|point| point[0] == 6_000.0));
        assert!(!cloud.points.iter().any(|point| point[0] == 6_001.0));
    }
}
