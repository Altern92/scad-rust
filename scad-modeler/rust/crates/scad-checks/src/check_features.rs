use regex::Regex;
use scad_core::record::{
    Bound, Geometry, Interval, Judged, Measured, Record, Sense, Source, judge,
};
use scad_core::{Checked, ExitMap, Outcome, Verdict, formula, markers};
use scad_geom2d::Ring;
use scad_mesh::Mesh;
use serde_json::json;
use std::{fs, path::Path, sync::LazyLock};

fn general_six(value: f64) -> String {
    let mut formatted = format!("{value:.6}");
    while formatted.contains('.') && formatted.ends_with('0') {
        formatted.pop();
    }
    if formatted.ends_with('.') {
        formatted.pop();
    }
    formatted
}

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[("none", 0), ("gauge", 5)],
};

pub(crate) static DECLARATION: LazyLock<Regex> = LazyLock::new(|| {
    crate::static_regex(
        r#"^\s*//\s*EXPECTED_HOLE\s*:\s*\[\s*([0-9.eE+\-]+)\s*,\s*([0-9.eE+\-]+)\s*,\s*([0-9.eE+\-]+)\s*,\s*["']?([XYZxyz])["']?\s*,\s*([0-9.eE+\-]+)(?:\s*,\s*([0-9.eE+\-]+))?\s*\]"#,
    )
});

pub(crate) struct Hole {
    pub(crate) xyz: [f64; 3],
    pub(crate) axis: usize,
    pub(crate) diameter: f64,
    pub(crate) depth: Option<f64>,
    pub(crate) line: usize,
}

impl Hole {
    pub(crate) fn parse(capture: regex::Captures<'_>, line: usize) -> Option<Self> {
        let [x, y, z, axis, d] = [1, 2, 3, 4, 5].map(|index| &capture[index]);
        let axis = match axis {
            "X" | "x" => 0,
            "Y" | "y" => 1,
            _ => 2,
        };
        Some(Self {
            xyz: [x.parse().ok()?, y.parse().ok()?, z.parse().ok()?],
            axis,
            diameter: d.parse().ok()?,
            depth: capture
                .get(6)
                .map(|value| value.as_str().parse())
                .transpose()
                .ok()?,
            line,
        })
    }

    fn label(&self, scad: &Path) -> String {
        let xyz = self.xyz.map(general_six).join(", ");
        let basename = scad
            .file_name()
            .and_then(|part| part.to_str())
            .unwrap_or_default();
        let axis = ['X', 'Y', 'Z'][self.axis];
        format!(
            "Ø{} on {axis} at ({xyz}) [{basename}:{}]",
            general_six(self.diameter),
            self.line
        )
    }
}

pub(crate) fn containing_contour(
    loops: &[Ring],
    probe: [f64; 2],
) -> Result<(&Ring, usize), &'static str> {
    let polygon = loops
        .iter()
        .filter(|ring| ring.contains(probe))
        .min_by(|a, b| a.area().total_cmp(&b.area()))
        .ok_or("no closed contour encloses that point -- check the coordinates and that the axis is right")?;
    let representative = polygon
        .interior_point()
        .ok_or("the section produced no closed contours")?;
    let depth = loops
        .iter()
        .filter(|ring| ring.area() > polygon.area() && ring.contains(representative))
        .count();
    Ok((polygon, depth))
}

pub(crate) fn measure(mesh: &Mesh, hole: &Hole) -> Result<[f64; 3], &'static str> {
    let mut normal = [0.0; 3];
    normal[hole.axis] = 1.0;
    let axis = match hole.axis {
        0 => [1, 2],
        1 => [0, 2],
        _ => [0, 1],
    };
    let section = mesh
        .section(hole.xyz, normal)
        .ok_or("the cutting plane does not intersect the mesh")?;
    let loops: Vec<_> = section
        .closed
        .into_iter()
        .filter_map(|points| {
            Ring::new(
                points
                    .into_iter()
                    .map(|point| [point[axis[0]], point[axis[1]]])
                    .collect(),
            )
        })
        .collect();
    if loops.is_empty() {
        return Err("the section produced no closed contours");
    }
    let probe = [hole.xyz[axis[0]], hole.xyz[axis[1]]];
    let (polygon, depth) = containing_contour(&loops, probe)?;
    if depth % 2 == 0 {
        return Err(
            "the contour around that point is material (a pin or boss outline), not a cavity -- no hole there",
        );
    }
    let center = polygon.centroid();
    let offset = (center[0] - probe[0]).hypot(center[1] - probe[1]);
    Ok([
        2.0 * polygon.edge_distance(center),
        2.0 * polygon.farthest_vertex_distance(center),
        offset,
    ])
}

// Only report a resolution interval for a regular circular section. Polygonal
// or irregular declarations have no defensible single facet count.
pub(crate) fn regular_section_facets(mesh: &Mesh, xyz: [f64; 3], normal_axis: usize) -> usize {
    let mut normal = [0.0; 3];
    normal[normal_axis] = 1.0;
    let Some(section) = mesh.section(xyz, normal) else {
        return 0;
    };
    let axis = match normal_axis {
        0 => [1, 2],
        1 => [0, 2],
        _ => [0, 1],
    };
    let probe = [xyz[axis[0]], xyz[axis[1]]];
    let Some(points) = section.closed.into_iter().min_by(|a, b| {
        let mean_radius = |points: &Vec<[f64; 3]>| {
            points
                .iter()
                .map(|p| (p[axis[0]] - probe[0]).hypot(p[axis[1]] - probe[1]))
                .sum::<f64>()
                / points.len().max(1) as f64
        };
        mean_radius(a).total_cmp(&mean_radius(b))
    }) else {
        return 0;
    };
    let points: Vec<_> = points
        .into_iter()
        .map(|p| [p[axis[0]] - probe[0], p[axis[1]] - probe[1]])
        .collect();
    let points = simplify_section_loop(points);
    if points.len() < 3 {
        return 0;
    }
    let radii: Vec<_> = points.iter().map(|p| p[0].hypot(p[1])).collect();
    let mean = radii.iter().sum::<f64>() / radii.len() as f64;
    if mean <= 0.0 || radii.iter().any(|r| (r - mean).abs() > mean * 0.02) {
        return 0;
    }
    let lengths: Vec<_> = points
        .iter()
        .copied()
        .zip(points.iter().copied().cycle().skip(1))
        .take(points.len())
        .map(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]))
        .collect();
    let mean_edge = lengths.iter().sum::<f64>() / lengths.len() as f64;
    if lengths
        .iter()
        .any(|e| (e - mean_edge).abs() > mean_edge * 0.02)
    {
        0
    } else {
        points.len()
    }
}

fn simplify_section_loop(mut points: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    if points.len() > 3 {
        let first = points[0];
        let last = *points.last().unwrap_or(&first);
        if (first[0] - last[0]).hypot(first[1] - last[1]) <= 1.0e-10 {
            points.pop();
        }
    }
    let scale = points
        .iter()
        .map(|point| point[0].abs().max(point[1].abs()))
        .fold(1.0_f64, f64::max);
    let tolerance = scale * scale * 1.0e-9;
    loop {
        if points.len() <= 3 {
            break;
        }
        let remove = (0..points.len()).find(|&index| {
            let a = points[(index + points.len() - 1) % points.len()];
            let b = points[index];
            let c = points[(index + 1) % points.len()];
            let ab = [b[0] - a[0], b[1] - a[1]];
            let bc = [c[0] - b[0], c[1] - b[1]];
            let cross = ab[0] * bc[1] - ab[1] * bc[0];
            let forward = ab[0] * bc[0] + ab[1] * bc[1] >= 0.0;
            cross.abs() <= tolerance && forward
        });
        let Some(index) = remove else {
            break;
        };
        points.remove(index);
    }
    points
}

pub(crate) fn facet_delta(diameter: f64, facets: usize) -> f64 {
    diameter * (1.0 - (std::f64::consts::PI / facets as f64).cos())
}

// Numeric values are bounded by the validated geometry and sampling limits in this routine.
#[allow(clippy::cast_possible_truncation)]
pub(crate) fn required_fn(diameter: f64, remaining_tolerance: f64) -> usize {
    if !diameter.is_finite() || diameter <= 0.0 {
        return 512;
    }
    let minimum = diameter * 1.0e-8;
    let maximum = (diameter * 0.05).max(minimum);
    let budget = remaining_tolerance.clamp(minimum.min(maximum), maximum);
    ((std::f64::consts::PI / (1.0 - budget / diameter).acos()).ceil() as usize).clamp(3, 512)
}

fn usage(message: String) -> Outcome {
    Outcome::new(Verdict::Usage(message.clone()), Vec::new()).with_stderr(vec![message])
}

pub fn run(stl: &Path, scad: &Path, tolerance: f64) -> Outcome {
    run_impl(stl, scad, tolerance, None)
}

/// Evaluate declared holes using a mesh already loaded by the caller.
pub(crate) fn run_with_mesh(stl: &Path, scad: &Path, tolerance: f64, mesh: &Mesh) -> Outcome {
    run_impl(stl, scad, tolerance, Some(mesh))
}

// Numeric values are bounded by the validated geometry and sampling limits in this routine.
#[allow(clippy::cast_possible_truncation)]
fn run_impl(stl: &Path, scad: &Path, tolerance: f64, supplied_mesh: Option<&Mesh>) -> Outcome {
    for path in [stl, scad] {
        if !path.is_file() {
            return usage(format!("ERROR: file not found: {}", path.display()));
        }
    }
    let malformed = match markers::unparsed(scad, "EXPECTED_HOLE", &DECLARATION) {
        Ok(lines) => lines,
        Err(error) => {
            return usage(format!(
                "ERROR: cannot read SCAD file {}: {error}",
                scad.display()
            ));
        }
    };
    if !malformed.is_empty() {
        return Outcome::new(Verdict::Fail, malformed.into_iter().map(|line| format!(
            "FAIL: cannot read declaration `{line}` in {} -- write it as the documented form (numbers, not placeholders); an unreadable declaration is not a measured one -- Hint: write the EXPECTED_HOLE declaration with literal numbers",
            scad.display()
        )).collect());
    }
    let source = match fs::read_to_string(scad) {
        Ok(source) => source.replace("\r\n", "\n").replace('\r', "\n"),
        Err(error) => {
            return usage(format!(
                "ERROR: cannot read SCAD file {}: {error}",
                scad.display()
            ));
        }
    };
    let mut holes = Vec::new();
    for (index, line) in source.lines().enumerate() {
        if let Some(capture) = DECLARATION.captures(line) {
            let Some(hole) = Hole::parse(capture, index + 1) else {
                return Outcome::new(Verdict::Fail, Vec::new()).with_stderr(vec![format!(
                    "ERROR: invalid hole coordinate in {}:{}",
                    scad.display(),
                    index + 1
                )]);
            };
            holes.push(hole);
        }
    }
    if holes.is_empty() {
        return Outcome::new(
            Verdict::NotApplicable("none".into()),
            vec![format!(
                "WARNING: no '// EXPECTED_HOLE: [x, y, z, \"Z\", d]' line in {}; skipping.",
                scad.display()
            )],
        );
    }
    let loaded_mesh;
    let mesh = if let Some(mesh) = supplied_mesh {
        mesh
    } else {
        loaded_mesh = match scad_mesh::load(stl) {
            Ok(mesh) if !mesh.faces.is_empty() => mesh,
            Ok(_) => return usage(format!("ERROR: STL is empty or invalid: {}", stl.display())),
            Err(error) => {
                return usage(format!(
                    "ERROR: cannot load mesh {}: {error}",
                    stl.display()
                ));
            }
        };
        &loaded_mesh
    };
    let mut stdout = Vec::new();
    let mut failures = Vec::new();
    let mut unmeasured = Vec::new();
    let mut inconclusive = Vec::new();
    let mut records = Vec::new();
    let mut judged_holes = 0usize;
    let basename = stl
        .file_name()
        .and_then(|part| part.to_str())
        .unwrap_or_default();
    let geometry = Geometry {
        path: stl.display().to_string(),
        sha256: crate::validate::hash(stl),
        repaired: false,
    };
    let requirement = Source {
        name: scad.display().to_string(),
        sha256: crate::validate::hash(scad),
    };
    for hole in &holes {
        let label = hole.label(scad);
        let [flats, corners, offset] = match measure(mesh, hole) {
            Ok(values) => values,
            Err(reason) => {
                unmeasured.push(format!("  - {label}: {reason}"));
                continue;
            }
        };
        let expected = hole.diameter;
        judged_holes += 1;
        let difference = flats - expected;
        let roundness_limit = flats / 30.0_f64.to_radians().cos() + tolerance;
        let (failed_before, inconclusive_before) = (failures.len(), inconclusive.len());
        // P64: across-flats about the centroid is exact for a regular n-gon section (NUM-001);
        // an irregular section has only the across-corners spread as an empirical interval.
        let facets = regular_section_facets(mesh, hole.xyz, hole.axis);
        let error = difference.abs();
        let uncertainty = if facets >= 3 {
            Interval {
                lo: error,
                hi: error,
                bound: Bound::Proven,
                basis: format!(
                    "regular {facets}-gon section: across-flats about its centre is exact (NUM-001)"
                ),
            }
        } else {
            let spread = corners - flats;
            Interval {
                lo: error - spread,
                hi: error + spread,
                bound: Bound::Empirical,
                basis: "irregular section: across-corners minus across-flats spread".into(),
            }
        };
        let class = uncertainty.evidence_class();
        let straddles = judge(&uncertainty, tolerance, Sense::AtMost) == Judged::Inconclusive;
        let mut measured = Measured {
            value: error,
            unit: "mm".into(),
            uncertainty: Some(uncertainty),
            limit: tolerance,
            sense: Sense::AtMost,
        };
        let mut resolve = serde_json::Value::Null;
        'hole: {
            if corners > roundness_limit {
                failures.push(format!(
                "  - {label}: not round: across corners {corners:.3} mm vs across flats {flats:.3} mm (ratio {:.2} > 1.155, a hexagon) -- a slot or oval, a pin or bearing is free along it -- Hint: make the hole round in the part's .scad, or declare the slot some other way",
                corners / flats
            ));
                measured = exact(corners, roundness_limit, "across corners of the section");
                break 'hole;
            }
            if difference.abs() > tolerance || offset > tolerance {
                if difference.abs() <= tolerance {
                    measured = exact(offset, tolerance, "axis offset of the section centroid");
                }
                let off_note = if offset > tolerance {
                    format!("; axis offset {offset:.3} mm > tol {tolerance:.3} mm")
                } else {
                    String::new()
                };
                let hint = if difference.abs() > tolerance
                    && difference < 0.0
                    && corners != 0.0
                    && corners > expected - tolerance
                {
                    format!(
                        "  -> Hint: across corners is {corners:.3} mm, so this is inscribed-polygon undersizing, not a wrong parameter. Use true_hole_d() or set $fa/$fs finer."
                    )
                } else {
                    " -- Hint: fix the hole diameter/position in the part's .scad, or correct the EXPECTED_HOLE declaration".to_owned()
                };
                failures.push(format!("  - {label}: across-flats {flats:.3} mm, expected {expected:.3} mm (off by {difference:+.3} mm, tol {tolerance:.3} mm){off_note}{hint}"));
            } else {
                if straddles {
                    let fn_ = required_fn(expected, tolerance - error);
                    resolve = json!({ "fn": fn_ });
                    inconclusive.push(format!(
                    "INCONCLUSIVE: {label}: the section is not a regular polygon, so across-flats {flats:.3} mm has only an empirical spread of +-{:.3} mm (across corners {corners:.3} mm), which reaches past tol {tolerance:.3} mm -- Hint: render the hole as a regular polygon with $fn >= {fn_}, then recheck",
                    corners - flats
                ));
                    break 'hole;
                }
                if let Some(depth) = hole.depth {
                    let failure_count = failures.len();
                    if !depth.is_finite()
                        || depth <= 0.0
                        || tolerance < 0.0
                        || tolerance >= expected
                    {
                        return usage(format!(
                            "ERROR: {}: depth requires a positive finite length and tolerance below the declared diameter",
                            label
                        ));
                    }
                    let mut direction = [0.0; 3];
                    direction[hole.axis] = 1.0;
                    let start = std::array::from_fn(|i| hole.xyz[i] - direction[i] * depth / 2.0);
                    if !mesh.topology().is_watertight {
                        inconclusive.push(format!(
                        "INCONCLUSIVE: {label}: cannot measure depth gauge on a non-watertight mesh"
                    ));
                        break 'hole;
                    }
                    if let Some([lo, hi]) = mesh.metrics().bounds {
                        let axis = hole.axis;
                        if start[axis] < lo[axis] - 1.0e-6
                            || start[axis] + depth > hi[axis] + 1.0e-6
                        {
                            failures.push(format!(
                            "  - {label}: declared depth {depth} mm extends outside the mesh along {} -- Hint: shorten the declared depth to the part, or check the hole position",
                            ['X', 'Y', 'Z'][axis]
                        ));
                            break 'hole;
                        }
                    }
                    let gauge_blocked = match crate::bore_reachability::wall_intrudes(
                        mesh,
                        start,
                        direction,
                        depth,
                        (expected - tolerance) / 2.0,
                    ) {
                        Ok(blocked) => blocked,
                        Err(error) => {
                            inconclusive.push(format!(
                                "INCONCLUSIVE: could not measure depth gauge for {label}: {error}"
                            ));
                            break 'hole;
                        }
                    };
                    if gauge_blocked {
                        failures.push(format!("  - {label}: depth gauge intersects material over {depth} mm (gauge Ø{:.3} mm; required: clear over the whole declared depth) -- Hint: clear the bore along the declared depth", expected - tolerance));
                        break 'hole;
                    }
                    let inset = 1.0e-4_f64.min(depth / 4.0);
                    let count = (((depth.min(50.0) / 0.5).ceil() as usize) + 1).clamp(3, 101);
                    let mut offsets = (0..count)
                        .map(|step| {
                            -depth / 2.0
                                + inset
                                + (depth - 2.0 * inset) * step as f64 / (count - 1) as f64
                        })
                        .collect::<Vec<_>>();
                    // The bore can change size only where its wall has a vertex: section just above and below each.
                    let mut levels = mesh
                        .vertices
                        .iter()
                        .map(|point| -> [f64; 3] {
                            std::array::from_fn(|i| point[i] - hole.xyz[i])
                        })
                        .filter(|d| {
                            let radial = (0..3).filter(|i| *i != hole.axis).map(|i| d[i] * d[i]);
                            radial.sum::<f64>().sqrt() <= 0.75 * expected
                        })
                        .map(|d| d[hole.axis])
                        .collect::<Vec<_>>();
                    levels.sort_by(f64::total_cmp);
                    levels.dedup_by(|a, b| (*a - *b).abs() <= 1.0e-8);
                    let limit = depth / 2.0 - inset;
                    offsets.extend(
                        levels
                            .iter()
                            .flat_map(|level| [level - 1.0e-4, level + 1.0e-4])
                            .filter(|offset| offset.abs() < limit),
                    );
                    let section_cap = 2048;
                    let omitted_sections = offsets.len() > section_cap;
                    offsets.truncate(section_cap);
                    for offset in offsets {
                        let mut sample = Hole {
                            xyz: hole.xyz,
                            axis: hole.axis,
                            diameter: hole.diameter,
                            depth: None,
                            line: hole.line,
                        };
                        sample.xyz[hole.axis] += offset;
                        let Ok([sample_flats, sample_corners, sample_offset]) =
                            measure(mesh, &sample)
                        else {
                            failures.push(format!("  - {label}: depth section at offset {offset:.3} mm could not be measured (no closed hole outline there; required: Ø{expected:.3} mm over the declared depth {depth} mm) -- Hint: make the hole continuous over its declared depth"));
                            break;
                        };
                        if (sample_flats - expected).abs() > tolerance
                            || sample_offset > tolerance
                            || sample_corners
                                > sample_flats / 30.0_f64.to_radians().cos() + tolerance
                        {
                            failures.push(format!("  - {label}: depth section at offset {offset:.3} mm: across-flats {sample_flats:.3} mm, across-corners {sample_corners:.3} mm, axis offset {sample_offset:.3} mm; required across-flats {expected:.3} mm +- {tolerance:.3} mm, axis offset <= {tolerance:.3} mm, round -- Hint: keep the hole the declared size and axis over its whole depth in the part's .scad, or correct the EXPECTED_HOLE depth"));
                            break;
                        }
                    }
                    if failures.len() > failure_count {
                        break 'hole;
                    }
                    if omitted_sections {
                        inconclusive.push(format!(
                            "INCONCLUSIVE: {label}: section limit ({section_cap}) omitted mesh vertex levels within declared depth"
                        ));
                        break 'hole;
                    }
                }
                stdout.push(format!(
                "  OK: {label} -- across-flats {flats:.3} mm (across corners {corners:.3} mm{})",
                hole.depth
                    .map_or(String::new(), |depth| format!(", depth {depth} mm"))
            ));
            }
        }
        let verdict = if failures.len() > failed_before {
            Judged::Fail
        } else if inconclusive.len() > inconclusive_before {
            Judged::Inconclusive
        } else {
            Judged::Pass
        };
        let xyz = hole.xyz.map(general_six).join(", ");
        let mut record = Record::new(
            format!(
                "features {basename} {}({xyz}) Ø{}",
                ['X', 'Y', 'Z'][hole.axis],
                general_six(expected)
            ),
            "features",
            env!("CARGO_PKG_VERSION"),
            verdict,
            class,
        );
        let mut axis_direction = [0.0; 3];
        axis_direction[hole.axis] = 1.0;
        let part_id = scad_core::model::PartId(
            scad.file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or_default()
                .to_owned(),
        );
        record.feature_id = Some(
            scad_core::model::Feature::geometric_id(
                &part_id,
                scad_core::model::FeatureKind::Hole,
                &scad_core::model::FeatureGeometry::Hole {
                    axis_point: hole.xyz,
                    axis_direction,
                    diameter_mm: hole.diameter,
                    depth_mm: hole.depth.unwrap_or(0.0),
                    through: false,
                },
            )
            .0,
        );
        record.formulas = vec![formula::NUM_001, formula::NUM_007];
        if !resolve.is_null() {
            record.formulas.push(formula::NUM_003);
        }
        record.assumptions = vec![
            "a hole is judged by its across-flats (the largest pin that passes)".into(),
            format!("tolerance {tolerance} mm"),
        ];
        record.measured = Some(measured);
        record.resolve = resolve;
        record.derived_from.geometry = vec![geometry.clone()];
        record.derived_from.solver = Some("scad-mesh section".into());
        record.derived_from.requirement_source = Some(requirement.clone());
        if let Err(message) = scad_core::record::push(&record, &mut records) {
            inconclusive.push(message);
        } else if record.verdict == Judged::Pass
            && record
                .derived_from
                .requirement_source
                .as_ref()
                .is_some_and(|source| source.sha256.as_deref().is_none_or(str::is_empty))
            && records
                .last()
                .is_some_and(|value| value["verdict"] == "INCONCLUSIVE")
        {
            inconclusive.push(format!(
                "INCONCLUSIVE: features: no traceable requirement source for {}",
                record.id
            ));
        }
    }
    if !unmeasured.is_empty() {
        stdout.push("ERROR: declared holes that could not be measured:".into());
        stdout.extend(unmeasured);
        return Outcome::new(Verdict::Usage("unmeasured hole".into()), stdout);
    }
    if !failures.is_empty() {
        let name = stl
            .file_name()
            .and_then(|part| part.to_str())
            .unwrap_or_default();
        stdout.push(format!("FAIL: {name} hole geometry:"));
        stdout.extend(failures);
        return with_records(Outcome::new(Verdict::Fail, stdout), records);
    }
    if !inconclusive.is_empty() {
        stdout.extend(inconclusive);
        return with_records(
            Outcome::new(Verdict::Inconclusive("gauge".into()), stdout),
            records,
        );
    }
    stdout.push(format!(
        "OK: {} declared hole(s) within {tolerance:?} mm across-flats.",
        holes.len()
    ));
    with_records(
        Outcome::new(
            Verdict::Passed(
                Checked::new(judged_holes)
                    .unwrap_or_else(|| unreachable!("checked count is positive")),
            ),
            stdout,
        ),
        records,
    )
}

fn with_records(outcome: Outcome, records: Vec<serde_json::Value>) -> Outcome {
    Outcome {
        json: Some(json!({ "records": records })),
        ..outcome
    }
}

/// A quantity read exactly off the section vertices.
fn exact(value: f64, limit: f64, what: &str) -> Measured {
    Measured {
        value,
        unit: "mm".into(),
        uncertainty: Some(Interval {
            lo: value,
            hi: value,
            bound: Bound::Proven,
            basis: format!("{what}, exact from the section vertices"),
        }),
        limit,
        sense: Sense::AtMost,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn numeric_helpers_pin_resolution_and_six_digit_formatting() {
        assert_eq!(general_six(3.125), "3.125");
        assert_eq!(general_six(4.0), "4");
        assert_eq!(
            facet_delta(10.0, 8),
            10.0 * (1.0 - (std::f64::consts::PI / 8.0).cos())
        );
        assert!(facet_delta(10.0, 32) < facet_delta(10.0, 8));
        assert_eq!(required_fn(0.0, 0.1), 512);
        let facets = required_fn(10.0, 0.05);
        assert!((3..=512).contains(&facets));
        assert!(facet_delta(10.0, facets) <= 0.05 + 1e-10);
    }

    // Formula registry NUM-001 / NUM-003 (docs/formulas.md example: R 25 mm, eps 0.010 mm -> n 112,
    // radial error 0.009834 mm). facet_delta and required_fn work on diameters (2e, 2 eps).
    #[test]
    fn formula_num_001_reference_r25_n112() {
        assert!((facet_delta(50.0, 112) / 2.0 - 0.009_834).abs() < 5e-7);
    }

    #[test]
    fn formula_num_001_negative_n111_exceeds_the_budget() {
        assert!(facet_delta(50.0, 111) / 2.0 > 0.010);
    }

    #[test]
    fn formula_num_003_reference_r25_eps0_010_gives_112() {
        assert_eq!(required_fn(50.0, 0.020), 112);
    }

    #[test]
    fn formula_num_003_negative_tighter_budget_needs_more_segments() {
        assert!(required_fn(50.0, 0.019) > 112);
        assert!(facet_delta(50.0, required_fn(50.0, 0.020) - 1) > 0.020);
    }

    #[test]
    fn required_fn_rejects_non_finite_diameter() {
        assert_eq!(required_fn(f64::NAN, 0.1), 512);
        assert_eq!(required_fn(f64::INFINITY, 0.1), 512);
    }

    #[test]
    fn section_simplification_keeps_non_closing_endpoint() {
        let points = vec![[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0], [0.5, 0.5]];
        assert_eq!(simplify_section_loop(points.clone()), points);
    }

    #[test]
    fn regular_section_facets_recognizes_each_principal_plane() {
        let mesh = polygon_hole_mesh(8.0, 16);
        for axis in 0..3 {
            let mut oriented = mesh.clone();
            if axis == 1 {
                for vertex in &mut oriented.vertices {
                    *vertex = [vertex[0], vertex[2], vertex[1]];
                }
            } else if axis == 0 {
                for vertex in &mut oriented.vertices {
                    *vertex = [vertex[2], vertex[1], vertex[0]];
                }
            }
            let mut xyz = [0.0, 0.0, 0.0];
            xyz[axis] = 5.0;
            assert_eq!(
                regular_section_facets(&oriented, xyz, axis),
                16,
                "axis {axis}"
            );
        }
    }

    #[test]
    fn measure_uses_the_y_axis_section_coordinates() {
        let mut mesh = polygon_hole_mesh(8.0, 128);
        for vertex in &mut mesh.vertices {
            *vertex = [vertex[0], vertex[2], vertex[1]];
        }
        let hole = Hole {
            xyz: [0.0, 5.0, 0.0],
            axis: 1,
            diameter: 10.0,
            depth: None,
            line: 1,
        };
        let [flats, corners, offset] = measure(&mesh, &hole).unwrap();
        assert!((flats - 8.0).abs() < 0.01, "flats={flats}");
        assert!(corners > flats, "corners={corners}, flats={flats}");
        assert!(offset < 1e-10, "offset={offset}");
    }

    #[test]
    fn section_simplification_removes_only_a_repeated_closure_vertex() {
        let square = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0], [0.0, 0.0]];
        assert_eq!(simplify_section_loop(square).len(), 4);
        let open = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        assert_eq!(simplify_section_loop(open).len(), 4);
    }

    // Numeric values are bounded by the validated geometry and sampling limits in this routine.
    #[allow(clippy::cast_possible_truncation)]
    fn polygon_hole_mesh(inner_diameter: f64, facets: usize) -> Mesh {
        let mut vertices = Vec::new();
        for z in [0.0, 10.0] {
            for radius in [10.0, inner_diameter / 2.0] {
                for index in 0..facets {
                    let angle = std::f64::consts::TAU * index as f64 / facets as f64;
                    vertices.push([radius * angle.cos(), radius * angle.sin(), z]);
                }
            }
        }
        let mut faces = Vec::new();
        for ring in 0..2 {
            for index in 0..facets {
                let next = (index + 1) % facets;
                let a = (ring * facets + index) as u32;
                let b = (ring * facets + next) as u32;
                let c = ((2 + ring) * facets + index) as u32;
                let d = ((2 + ring) * facets + next) as u32;
                faces.extend([[a, b, d], [a, d, c]]);
            }
        }
        Mesh { vertices, faces }
    }

    fn check_hole(inner_diameter: f64, facets: usize, expected: f64) -> Outcome {
        // Unique per call: tests with the same hole run in parallel threads of one process.
        let stem = std::env::temp_dir().join(format!(
            "scad-features-polygon-{facets}-{}-{}",
            inner_diameter.to_bits(),
            scad_core::unique_suffix()
        ));
        let path = stem.with_extension("scad");
        let stl = stem.with_extension("stl");
        fs::write(&stl, "").unwrap();
        fs::write(
            &path,
            format!("// EXPECTED_HOLE: [0, 0, 5, Z, {expected}]\n"),
        )
        .unwrap();
        let result = run_with_mesh(
            &stl,
            &path,
            0.05,
            &polygon_hole_mesh(inner_diameter, facets),
        );
        let _ = fs::remove_file(path);
        let _ = fs::remove_file(stl);
        result
    }

    #[test]
    fn two_declared_holes_count_two_mesh_comparisons() {
        let stem = std::env::temp_dir().join(format!(
            "scad-features-count-{}",
            scad_core::unique_suffix()
        ));
        let scad = stem.with_extension("scad");
        let stl = stem.with_extension("stl");
        fs::write(&stl, "").unwrap();
        fs::write(
            &scad,
            "// EXPECTED_HOLE: [0, 0, 5, Z, 10]\n// EXPECTED_HOLE: [0, 0, 5, Z, 10]\n",
        )
        .unwrap();
        let mesh = polygon_hole_mesh(10.0, 128);
        let output = run_with_mesh(&stl, &scad, 0.05, &mesh);
        assert_eq!(
            output.verdict,
            Verdict::Passed(
                Checked::new(2).unwrap_or_else(|| unreachable!("checked count is positive"))
            ),
            "{output:?}"
        );
        let _ = fs::remove_file(stl);
        let _ = fs::remove_file(scad);
    }

    #[test]
    fn coarse_fn8_hole_fails_with_inscribed_polygon_hint() {
        let result = check_hole(8.0, 8, 8.0);
        assert!(matches!(result.verdict, Verdict::Fail), "{result:?}");
        assert!(
            result.lines.iter().any(|line| line.contains("across-flats")
                && line.contains("inscribed-polygon undersizing")),
            "{result:?}"
        );
    }

    #[test]
    fn fine_polygon_hole_within_tolerance_passes() {
        let diameter = 10.0 / (std::f64::consts::PI / 128.0).cos();
        let result = check_hole(diameter, 128, 10.0);
        assert!(result.verdict.is_pass(), "{result:?}");
    }

    #[test]
    fn section_loop_simplification_removes_closure_and_collinear_triangle_vertices() {
        let circle: Vec<_> = (0..12)
            .map(|index| {
                let angle = std::f64::consts::TAU * index as f64 / 12.0;
                [5.0 * angle.cos(), 5.0 * angle.sin()]
            })
            .collect();
        let mut section = Vec::new();
        for index in 0..circle.len() {
            let a = circle[index];
            let b = circle[(index + 1) % circle.len()];
            section.push(a);
            section.push([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]);
        }
        section.push(circle[0]);
        assert_eq!(simplify_section_loop(section).len(), 12);
    }

    #[test]
    fn expected_hole_accepts_legacy_and_depth_forms() {
        let legacy = DECLARATION
            .captures("// EXPECTED_HOLE: [1, 2, 3, \"Z\", 4]")
            .unwrap();
        let depth = DECLARATION
            .captures("// EXPECTED_HOLE: [1, 2, 3, \"Z\", 4, 8.5]")
            .unwrap();
        assert_eq!(Hole::parse(legacy, 1).unwrap().depth, None);
        assert_eq!(Hole::parse(depth, 1).unwrap().depth, Some(8.5));
    }

    #[test]
    fn features_missing_stl_returns_usage() {
        let result = run(
            Path::new("/tmp/scad-features-missing.stl"),
            Path::new("/tmp/scad-features-missing.scad"),
            0.05,
        );
        assert!(matches!(result.verdict, Verdict::Usage(_)));
    }

    #[allow(clippy::cast_possible_truncation)]
    /// Watertight solid of revolution about Z: a closed chain of (radius, z) rings lofted in order.
    fn revolved(profile: &[(f64, f64)], facets: usize) -> Mesh {
        let mut vertices = Vec::new();
        for &(radius, z) in profile {
            for index in 0..facets {
                let angle = std::f64::consts::TAU * index as f64 / facets as f64;
                vertices.push([radius * angle.cos(), radius * angle.sin(), z]);
            }
        }
        let mut faces = Vec::new();
        for ring in 0..profile.len() {
            let next_ring = (ring + 1) % profile.len();
            for index in 0..facets {
                let next = (index + 1) % facets;
                let a = (ring * facets + index) as u32;
                let b = (ring * facets + next) as u32;
                let c = (next_ring * facets + index) as u32;
                let d = (next_ring * facets + next) as u32;
                faces.extend([[a, b, d], [a, d, c]]);
            }
        }
        Mesh { vertices, faces }
    }

    /// Tube 0..10 mm in Z, outer radius 10; bore radius `lower` below z = 5 and `upper` above.
    fn stepped_tube(lower: f64, upper: f64) -> Mesh {
        let n = 128;
        let r = |d: f64| d / 2.0 / (std::f64::consts::PI / n as f64).cos();
        revolved(
            &[
                (10.0, 0.0),
                (10.0, 10.0),
                (r(upper), 10.0),
                (r(upper), 5.0),
                (r(lower), 5.0),
                (r(lower), 0.0),
            ],
            n,
        )
    }

    fn grooved_tube(depth: f64, band_start: f64, band_end: f64) -> Mesh {
        let n = 128;
        let r = |d: f64| d / 2.0 / (std::f64::consts::PI / n as f64).cos();
        revolved(
            &[
                (10.0, 0.0),
                (10.0, depth),
                (r(10.0), depth),
                (r(10.0), band_end),
                (r(14.0), band_end),
                (r(14.0), band_start),
                (r(10.0), band_start),
                (r(10.0), 0.0),
            ],
            n,
        )
    }

    fn straight_tube(depth: f64) -> Mesh {
        let n = 128;
        let r = |d: f64| d / 2.0 / (std::f64::consts::PI / n as f64).cos();
        revolved(
            &[(10.0, 0.0), (10.0, depth), (r(10.0), depth), (r(10.0), 0.0)],
            n,
        )
    }

    fn check_decl(decl: &str, tolerance: f64, mesh: &Mesh) -> Outcome {
        let tag = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let base =
            std::env::temp_dir().join(format!("scad-features-depth-{}-{tag}", std::process::id()));
        let (scad, stl) = (base.with_extension("scad"), base.with_extension("stl"));
        fs::write(&stl, "").unwrap();
        fs::write(&scad, format!("// EXPECTED_HOLE: {decl}\n")).unwrap();
        let result = run_with_mesh(&stl, &scad, tolerance, mesh);
        let _ = fs::remove_file(scad);
        let _ = fs::remove_file(stl);
        result
    }
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    #[test]
    fn depth_gauge_passes_a_clear_bore_and_reports_the_depth() {
        let tube = stepped_tube(10.0, 10.0);
        assert!(tube.topology().is_watertight);
        let result = check_decl("[0, 0, 5, Z, 10, 10]", 0.05, &tube);
        assert!(result.verdict.is_pass(), "{result:?}");
        assert!(
            result
                .lines
                .iter()
                .any(|l| l.contains("OK:") && l.contains(", depth 10 mm")),
            "{result:?}"
        );
    }

    #[test]
    fn depth_gauge_catches_a_bore_that_narrows_inside_the_declared_depth() {
        // measured at z = 3 the bore is 10 mm, but from z = 5 it narrows to 8 mm
        let result = check_decl("[0, 0, 3, Z, 10, 6]", 0.05, &stepped_tube(10.0, 8.0));
        assert!(matches!(result.verdict, Verdict::Fail), "{result:?}");
        assert!(
            result
                .lines
                .iter()
                .any(|l| l.contains("depth gauge intersects material over 6 mm")),
            "{result:?}"
        );
    }

    #[test]
    fn depth_sections_find_short_oversize_band_between_regular_planes() {
        for (depth, center, start, end) in
            [(60.0, 30.0, 30.15, 30.45), (200.0, 100.0, 100.05, 101.95)]
        {
            let result = check_decl(
                &format!("[0, 0, {center}, Z, 10, {depth}]"),
                0.05,
                &grooved_tube(depth, start, end),
            );
            assert!(matches!(result.verdict, Verdict::Fail), "{result:?}");
        }
    }

    #[test]
    fn depth_sections_keep_plain_bore_passing() {
        let result = check_decl("[0, 0, 30, Z, 10, 60]", 0.05, &straight_tube(60.0));
        assert!(result.verdict.is_pass(), "{result:?}");
    }

    #[test]
    fn depth_section_scan_catches_a_bore_that_widens_inside_the_declared_depth() {
        // a wider bore does not block the gauge; the per-section scan must still FAIL it
        let result = check_decl("[0, 0, 3, Z, 10, 6]", 0.05, &stepped_tube(10.0, 11.0));
        assert!(matches!(result.verdict, Verdict::Fail), "{result:?}");
        assert!(
            result.lines.iter().any(|l| l.contains("depth section at offset") && l.contains("across-flats 11.000")),
            "{result:?}"
        );
    }

    #[test]
    fn depth_outside_the_mesh_fails_and_bad_depth_or_tolerance_is_usage() {
        let tube = stepped_tube(10.0, 10.0);
        // starts inside (z = 1) but runs past the top (z = 11)
        let result = check_decl("[0, 0, 6, Z, 10, 10]", 0.05, &tube);
        assert!(
            result
                .lines
                .iter()
                .any(|l| l.contains("depth 10 mm extends outside the mesh along Z")),
            "{result:?}"
        );
        assert!(matches!(
            check_decl("[0, 0, 5, Z, 10, 0]", 0.05, &tube).verdict,
            Verdict::Usage(_)
        ));
        assert!(matches!(
            check_decl("[0, 0, 5, Z, 10, 4]", 10.0, &tube).verdict,
            Verdict::Usage(_)
        ));
    }

    #[test]
    fn wrong_size_holes_get_the_parameter_hint_not_the_polygon_hint() {
        for (bore, expected) in [(10.5, 10.0), (9.0, 10.0)] {
            let result = check_decl(
                &format!("[0, 0, 5, Z, {expected}]"),
                0.05,
                &stepped_tube(bore, bore),
            );
            assert!(matches!(result.verdict, Verdict::Fail), "{result:?}");
            let line = result
                .lines
                .iter()
                .find(|l| l.contains("across-flats"))
                .unwrap();
            assert!(
                line.contains("correct the EXPECTED_HOLE declaration"),
                "{line}"
            );
            assert!(!line.contains("inscribed-polygon"), "{line}");
        }
    }

    fn records(outcome: &Outcome) -> Vec<serde_json::Value> {
        crate::schema_valid_records(outcome)
    }

    // P66 (E9): one record per declared hole; a regular n-gon section (also n < 8) is BOUNDED.
    #[test]
    fn hole_records_are_bounded_for_regular_sections_and_schema_valid() {
        let fine = check_hole(10.0 / (std::f64::consts::PI / 128.0).cos(), 128, 10.0);
        assert!(fine.verdict.is_pass());
        let r = &records(&fine)[0];
        assert!(
            r["id"]
                .as_str()
                .is_some_and(|id| id.starts_with("features scad-features-polygon-")
                    && id.ends_with(".stl Z(0, 0, 5) Ø10")),
            "{r:#}"
        );
        assert_eq!(r["check"], "features");
        assert_eq!(r["verdict"], "PASS");
        assert_eq!(r["evidence_class"], "BOUNDED");
        assert_eq!(r["formulas"], json!(["NUM-001", "NUM-007"]));
        assert_eq!(r["measured"]["uncertainty"]["bound"], "proven");
        assert_eq!(r["measured"]["limit"], 0.05);
        let sha = r["derived_from"]["geometry"][0]["sha256"].as_str();
        assert_eq!(sha.map(str::len), Some(64));
        let source_sha = r["derived_from"]["requirement_source"]["sha256"].as_str();
        assert!(source_sha.is_some_and(|sha| {
            sha.len() == 64 && sha.bytes().all(|byte| byte.is_ascii_hexdigit())
        }));
        // A regular hexagon is measured exactly too: no tightening for coarse small holes.
        let hexagon = check_hole(4.0 / (30.0_f64.to_radians()).cos(), 6, 4.0);
        assert!(hexagon.verdict.is_pass(), "{hexagon:?}");
        assert_eq!(records(&hexagon)[0]["evidence_class"], "BOUNDED");
        let coarse = check_hole(8.0, 8, 8.0);
        assert_eq!(coarse.verdict, Verdict::Fail);
        assert_eq!(records(&coarse)[0]["verdict"], "FAIL");
    }

    /// A plate whose hole outline is `inner` (both rings share the angles of `inner`).
    #[allow(clippy::cast_possible_truncation)]
    fn ring_mesh(inner: &[[f64; 2]]) -> Mesh {
        let n = inner.len();
        let mut vertices = Vec::new();
        for z in [0.0, 10.0] {
            for i in 0..n {
                let angle = std::f64::consts::TAU * i as f64 / n as f64;
                vertices.push([10.0 * angle.cos(), 10.0 * angle.sin(), z]);
            }
            vertices.extend(inner.iter().map(|p| [p[0], p[1], z]));
        }
        let mut faces = Vec::new();
        for ring in 0..2 {
            for index in 0..n {
                let next = (index + 1) % n;
                let a = (ring * n + index) as u32;
                let b = (ring * n + next) as u32;
                let c = ((2 + ring) * n + index) as u32;
                let d = ((2 + ring) * n + next) as u32;
                faces.extend([[a, b, d], [a, d, c]]);
            }
        }
        Mesh { vertices, faces }
    }

    // P64 tightening (E9): an irregular section (radii alternate 5.0 / 5.3 mm) whose across-flats
    // equals the declaration was a PASS in the old code (shown by running this test on the old
    // run_impl); its across-corners spread is only empirical and reaches past tol, so exit 5 naming $fn.
    #[test]
    fn irregular_section_straddling_tolerance_is_inconclusive_with_fn() {
        let inner: Vec<[f64; 2]> = (0..16)
            .map(|i| {
                let angle = std::f64::consts::TAU * f64::from(i) / 16.0;
                let r = if i % 2 == 0 { 5.0 } else { 5.3 };
                [r * angle.cos(), r * angle.sin()]
            })
            .collect();
        let mesh = ring_mesh(&inner);
        let probe = Hole {
            xyz: [0.0, 0.0, 5.0],
            axis: 2,
            diameter: 10.0,
            depth: None,
            line: 1,
        };
        let flats = measure(&mesh, &probe).map_or(f64::NAN, |m| m[0]);
        assert!(flats > 9.0 && flats < 10.6, "{flats}");
        let dir = std::env::temp_dir().join(format!(
            "scad-features-irregular-{}",
            scad_core::unique_suffix()
        ));
        let _ = fs::create_dir_all(&dir);
        let (stl, scad) = (dir.join("part.stl"), dir.join("part.scad"));
        let _ = fs::write(&stl, "");
        let _ = fs::write(&scad, format!("// EXPECTED_HOLE: [0, 0, 5, Z, {flats}]\n"));
        let out = run_with_mesh(&stl, &scad, 0.05, &mesh);
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(
            out.verdict,
            Verdict::Inconclusive("gauge".into()),
            "{out:?}"
        );
        assert_eq!(EXIT_MAP.code_for(&out.verdict), 5);
        assert!(
            out.lines
                .iter()
                .any(|l| l.starts_with("INCONCLUSIVE:") && l.contains("$fn >= ")),
            "{:?}",
            out.lines
        );
        let r = &records(&out)[0];
        assert_eq!(r["verdict"], "INCONCLUSIVE");
        assert_eq!(r["evidence_class"], "MEASURED");
        assert_eq!(r["measured"]["uncertainty"]["bound"], "empirical");
        assert_eq!(r["formulas"], json!(["NUM-001", "NUM-007", "NUM-003"]));
        assert!(r["resolve"]["fn"].as_u64().is_some_and(|n| n >= 3), "{r:#}");
    }

    // P66 MissingHash: a hole record without a geometry digest never PASSes.
    #[test]
    fn hole_record_without_geometry_hash_is_inconclusive_not_pass() {
        let mut r = Record::new(
            "k",
            "features",
            "0",
            Judged::Pass,
            scad_core::record::EvidenceClass::Bounded,
        );
        r.derived_from.geometry = vec![Geometry {
            path: "part.stl".into(),
            sha256: None,
            repaired: false,
        }];
        let mut out = Vec::new();
        let error = scad_core::record::push(&r, &mut out).unwrap_err();
        assert!(
            error.starts_with("INCONCLUSIVE: features:") && out.is_empty(),
            "{error}"
        );
        r.verdict = Judged::Fail;
        assert_eq!(scad_core::record::push(&r, &mut out), Ok(()));
    }

    #[test]
    fn feature_record_with_an_unhashed_requirement_cannot_pass() {
        let mut record = Record::new(
            "feature limit",
            "features",
            env!("CARGO_PKG_VERSION"),
            Judged::Pass,
            scad_core::record::EvidenceClass::Measured,
        );
        record.derived_from.requirement_source = Some(Source {
            name: "features.json".into(),
            sha256: None,
        });
        let mut records = Vec::new();
        assert_eq!(scad_core::record::push(&record, &mut records), Ok(()));
        assert_eq!(records[0]["verdict"], "INCONCLUSIVE");
    }
}
