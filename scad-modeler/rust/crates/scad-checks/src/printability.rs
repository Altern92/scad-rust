use rayon::prelude::*;
use scad_core::record::{
    Bound, EvidenceClass, Geometry, Interval, Judged, Measured, Record, Sense,
};
use scad_core::{ExitMap, Outcome, Verdict, num};
use scad_mesh::{
    Containment, Mesh, Point,
    query::{QueryMesh, QueryPose},
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path};

fn record(
    id: &str,
    verdict: Judged,
    class: EvidenceClass,
    stl: &Path,
    measured: Option<Measured>,
    assumptions: Vec<String>,
) -> Record {
    let mut record = Record::new(
        id,
        "printability",
        env!("CARGO_PKG_VERSION"),
        verdict,
        class,
    );
    record.derived_from.geometry.push(Geometry {
        path: stl.display().to_string(),
        sha256: crate::validate::hash(stl),
        repaired: false,
    });
    record.derived_from.solver = Some("scad-mesh printability sampling".into());
    record.measured = measured;
    record.assumptions = assumptions;
    record
}

fn measured(
    value: f64,
    uncertainty: f64,
    unit: &str,
    limit: f64,
    sense: Sense,
    basis: &str,
) -> Measured {
    Measured {
        value,
        unit: unit.into(),
        uncertainty: Some(Interval {
            lo: value - uncertainty,
            hi: value + uncertainty,
            bound: Bound::Empirical,
            basis: basis.into(),
        }),
        limit,
        sense,
    }
}

fn append_record(records: &mut Vec<Value>, record: &Record) {
    // A missing digest cannot support PASS; retain the explicit inconclusive finding in the
    // record stream when the shared push helper rejects its untraceable geometry.
    if let Err(message) = scad_core::record::push(record, records) {
        let mut value = json!({
            "id": record.id,
            "check": record.check,
            "checker_version": record.checker_version,
            "verdict": "INCONCLUSIVE",
            "evidence_class": record.evidence_class.as_str(),
            "severity": record.severity,
            "applicability": record.applicability,
            "assumptions": record.assumptions,
            "formulas": record.formulas,
            "measured": record.measured.as_ref().map(|m| json!({"value":m.value,"unit":m.unit,"uncertainty":m.uncertainty.as_ref().map(|u| json!({"lo":u.lo,"hi":u.hi,"bound":"empirical","basis":u.basis})),"limit":m.limit,"sense":match m.sense { Sense::AtMost => "at_most", Sense::AtLeast => "at_least" }})),
            "resolve": record.resolve,
            "derived_from": {"geometry": record.derived_from.geometry.iter().map(|g| json!({"path":g.path,"sha256":g.sha256,"repaired":g.repaired})).collect::<Vec<_>>(),"solver":record.derived_from.solver,"material_source":null,"requirement_source":null},
            "environment": {"openscad":null,"libs_lock_sha256":null,"os":std::env::consts::OS,"arch":std::env::consts::ARCH},
        });
        let _ = message;
        if let Some(object) = value.as_object_mut() {
            object.insert("assumptions".into(), json!(record.assumptions));
        }
        records.push(value);
    }
}

mod p38_advisories;
mod p38_layers;
mod p38_overhang;

const BRIDGE_MAX_MM: f64 = 5.0;
const MIN_REGION_MM2: f64 = 1.0;

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: Some(2),
    usage: 4,
    extra: &[],
};

fn usage(message: String) -> Outcome {
    Outcome::new(Verdict::Usage(message.clone()), Vec::new()).with_stderr(vec![message])
}
fn dot(a: Point, b: Point) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}
fn norm(a: Point) -> f64 {
    dot(a, a).sqrt()
}
fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}
fn scale(a: Point, s: f64) -> Point {
    a.map(|x| x * s)
}
fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[derive(Clone, Copy)]
struct Face {
    center: Point,
    normal: Point,
    area: f64,
}
fn faces(mesh: &Mesh) -> Vec<Face> {
    mesh.faces
        .iter()
        .map(|face| {
            let [a, b, c] =
                face.map(|i| mesh.vertices.get(i as usize).copied().unwrap_or([0.0; 3]));
            let n = cross(sub(b, a), sub(c, a));
            let twice = norm(n);
            Face {
                center: scale(
                    [a[0] + b[0] + c[0], a[1] + b[1] + c[1], a[2] + b[2] + c[2]],
                    1.0 / 3.0,
                ),
                normal: if twice.is_finite() && twice > 0.0 {
                    scale(n, 1.0 / twice)
                } else {
                    [0.0; 3]
                },
                area: if twice.is_finite() { twice / 2.0 } else { 0.0 },
            }
        })
        .collect()
}

fn samples(n: usize, cap: usize) -> Vec<usize> {
    if n <= cap {
        (0..n).collect()
    } else {
        scad_mesh::sampling::sample_face_indices_seed_zero(n, cap)
    }
}

fn thickness(
    query: Option<&QueryMesh>,
    fs: &[Face],
    min_wall: f64,
    cap: usize,
) -> (Option<f64>, usize, usize, usize) {
    let n = fs.len();
    let idx = samples(n, cap);
    let Some(query) = query else {
        return (None, idx.len(), 0, idx.len());
    };
    let mut ts = Vec::new();
    let mut misses = 0;
    for i in &idx {
        let f = fs[*i];
        let origin = sub(f.center, scale(f.normal, 1e-4));
        match query.cast_ray(
            &QueryPose::IDENTITY,
            origin,
            scale(f.normal, -1.0),
            f64::MAX,
        ) {
            Ok(Some(hit)) => ts.push(hit.distance),
            _ => misses += 1,
        }
    }
    let Some(min) = ts.iter().copied().min_by(f64::total_cmp) else {
        return (None, idx.len(), 0, misses);
    };
    let below = ts.iter().filter(|t| **t < min_wall).count();
    (Some(min), idx.len(), below, misses)
}

const DRAIN_HOLE_MM: f64 = 3.5;
const INPLACE_GAP_MM: f64 = 0.5;
const SLS_GAP_MM: f64 = 0.6;
const MAX_THICK_SAMPLES: usize = 2_000_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PrintProcess {
    #[default]
    Fdm,
    Sla,
    Sls,
}

impl PrintProcess {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "fdm" => Some(Self::Fdm),
            "sla" => Some(Self::Sla),
            "sls" => Some(Self::Sls),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Fdm => "fdm",
            Self::Sla => "sla",
            Self::Sls => "sls",
        }
    }

    fn default_gap(self) -> f64 {
        match self {
            Self::Sls => SLS_GAP_MM,
            Self::Fdm | Self::Sla => INPLACE_GAP_MM,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PrintabilityOptions {
    pub process: PrintProcess,
    pub bed: Option<Point>,
    pub layer: Option<f64>,
    pub inplace_gap: Option<f64>,
    pub max_thick: Option<f64>,
}

fn bounds(mesh: &Mesh) -> Option<[Point; 2]> {
    mesh.metrics().bounds
}

fn build_extents(mesh: &Mesh, axis: Point) -> Point {
    const X: Point = [1.0, 0.0, 0.0];
    const Y: Point = [0.0, 1.0, 0.0];
    const Z: Point = [0.0, 0.0, 1.0];
    let up = scale(axis, 1.0 / norm(axis));
    let basis = match up.iter().position(|v| v.abs() > 0.999) {
        Some(0) => [Y, Z, X],
        Some(1) => [X, Z, Y],
        Some(2) => [X, Y, Z],
        _ => {
            let across = cross(up, if up[0].abs() < 0.9 { X } else { Y });
            let across = scale(across, 1.0 / norm(across));
            [cross(up, across), across, up]
        }
    };
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for &vertex in &mesh.vertices {
        for (i, &direction) in basis.iter().enumerate() {
            let coordinate = dot(vertex, direction);
            lo[i] = lo[i].min(coordinate);
            hi[i] = hi[i].max(coordinate);
        }
    }
    sub(hi, lo)
}

fn report_build_volume(
    extents: Point,
    bed: Option<Point>,
    lines: &mut Vec<String>,
    failures: &mut Vec<String>,
) {
    const TURNS: [[usize; 3]; 5] = [[0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]];
    let limits = bed.unwrap_or([256.0; 3]);
    let fits = |extents: Point| extents.into_iter().zip(limits).all(|(e, b)| e <= b + 1e-6);
    let extents_text = |[x, y, z]: Point| format!("{x:.1} x {y:.1} x {z:.1}");
    let part = extents_text(extents);
    let [x, y, z] = limits.map(|v| crate::scad_render::significant(v, 6));
    let limits = format!("{x} x {y} x {z}");
    let default = if bed.is_some() {
        ""
    } else {
        " (default bed, unverified: set --bed)"
    };
    let fits_as_built = fits(extents);
    let status = if fits_as_built {
        "fits"
    } else {
        "DOES NOT FIT"
    };
    lines.push(format!(
        "Build volume: part {part} mm (build axis last) vs bed {limits} mm{default} -- {status}."
    ));
    if fits_as_built {
        return;
    }
    let turned = TURNS
        .into_iter()
        .map(|turn| turn.map(|i| extents[i]))
        .find(|&e| fits(e));
    let hint = turned.map_or_else(
        || " No 90 deg turn fits either.".to_owned(),
        |extents| format!(" It would fit after a 90 deg turn (extents {}); that changes the build direction, re-check overhang.", extents_text(extents)),
    );
    let message = format!("BUILD VOLUME: part {part} mm exceeds bed {limits} mm.{hint}");
    if bed.is_some() {
        failures.push(format!(
            "{message} Hint: shrink the part, split it, or pass the real --bed X Y Z."
        ));
    } else {
        lines.push(format!(
            "WARN: {message} (default bed 256^3 unverified; pass --bed X Y Z)"
        ));
    }
}

fn report_overhang(
    overhang: &p38_overhang::Overhang,
    axis: Point,
    angle: f64,
    lines: &mut Vec<String>,
    failures: &mut Vec<String>,
) {
    let total = overhang.total_down_area;
    if total == 0.0 {
        lines.push("Overhang: no downward-facing area at all -- nothing to flag.".into());
        return;
    }
    let bad: f64 = overhang.regions.iter().map(|(area, _)| area).sum();
    let percent = 100.0 * bad / total;
    let worst = 90.0 - overhang.worst_angle.unwrap_or(90.0);
    lines.push(format!(
        "Overhang: {bad:.1} mm^2 of {total:.1} mm^2 downward-facing area ({percent:.1}%) exceeds {angle:.0} deg from vertical (worst face {worst:.1} deg from vertical)."
    ));
    for (index, (area, [x, y, z])) in overhang.regions.iter().enumerate() {
        lines.push(format!(
            "  overhang region {}: {area:.1} mm^2, centre ({x:.1}, {y:.1}, {z:.1})",
            index + 1
        ));
    }
    if overhang.small > 0 {
        lines.push(format!(
            "  {} region(s) under {MIN_REGION_MM2} mm^2 ignored (floor unverified: text-to-cad's own value).",
            overhang.small
        ));
    }
    for &(area, span, [x, y, z]) in &overhang.bridges {
        let status = if span <= BRIDGE_MAX_MM {
            format!("ok (<= {BRIDGE_MAX_MM} mm)")
        } else {
            failures.push(format!(
                "BRIDGE SPAN: flat ceiling {area:.1} mm^2 at ({x:.1}, {y:.1}, {z:.1}) spans {span:.1} mm > {BRIDGE_MAX_MM} mm between its supports -- will sag. Hint: add a support under the span, split it, or change the print orientation."
            ));
            "TOO LONG".to_owned()
        };
        lines.push(format!(
            "  bridge: {area:.1} mm^2 flat ceiling carried both sides, span {span:.1} mm at ({x:.1}, {y:.1}, {z:.1}) -- {status}"
        ));
    }
    if bad > 0.0 {
        let [x, y, z] = axis;
        let mut message = format!(
            "UNSUPPORTED OVERHANG: {bad:.1} mm^2 in {} region(s) steeper than {angle:.0} deg from vertical (build axis ({x:?}, {y:?}, {z:?})) -- will need support material or a different print orientation. Hint: change the print orientation, or add a chamfer/45 deg slope on the overhanging faces.",
            overhang.regions.len()
        );
        if overhang.arcs > 0 {
            message.push_str(&format!(
                " {} region(s) curve round a horizontal axis (a horizontal hole or arch roof): give it a 45 deg teardrop or diamond top (patterns.scad has no helper yet; a hull of the circle and a point r*sqrt(2) above its centre).",
                overhang.arcs
            ));
        }
        failures.push(message);
    }
}

fn report_knife_edges(mesh: &Mesh, faces: &[Face], lines: &mut Vec<String>) {
    let mut edges = BTreeMap::<_, Vec<_>>::new();
    for (face_index, &[a, b, c]) in mesh.faces.iter().enumerate() {
        for (start, end, opposite) in [(a, b, c), (b, c, a), (c, a, b)] {
            edges
                .entry((start.min(end), start.max(end)))
                .or_default()
                .push((face_index, opposite));
        }
    }
    let mut sharp = Vec::new();
    for ((a, b), faces_at_edge) in edges {
        let [(first, _), (second, other)] = faces_at_edge.as_slice() else {
            continue;
        };
        let [a, b, other] = [a, b, *other].map(|index| mesh.vertices[index as usize]);
        let normal = faces[*first].normal;
        let turn = dot(normal, faces[*second].normal).clamp(-1.0, 1.0);
        let angle = 180.0 - turn.acos().to_degrees();
        if angle < 45.0 && dot(normal, sub(other, a)) < 0.0 {
            sharp.push((angle, norm(sub(a, b)), scale(add(a, b), 0.5)));
        }
    }
    if sharp.is_empty() {
        return;
    }
    sharp.sort_by(|a, b| a.0.total_cmp(&b.0));
    let examples = sharp
        .iter()
        .take(4)
        .map(|(angle, length, [x, y, z])| {
            format!("{angle:.0} deg at ({x:.1}, {y:.1}, {z:.1}) len {length:.1}")
        })
        .collect::<Vec<_>>()
        .join("; ");
    lines.push(format!(
        "WARN: KNIFE EDGE: {} convex edge piece(s) sharper than 45 deg, e.g. {examples} -- thin sharp edges print poorly and break; add a chamfer or radius (threshold unverified: text-to-cad's own value).",
        sharp.len()
    ));
}

fn report_bed_contact(mesh: &Mesh, faces: &[Face], up: Point, eps: f64, lines: &mut Vec<String>) {
    let min_height = faces
        .iter()
        .map(|face| dot(face.center, up))
        .fold(f64::INFINITY, f64::min);
    let mut angles = BTreeMap::<u32, f64>::new();
    for (face, &[a, b, c]) in faces.iter().zip(&mesh.faces) {
        if dot(face.center, up) > min_height + eps || dot(face.normal, up) >= -0.99 {
            continue;
        }
        for (corner, left, right) in [(a, b, c), (b, c, a), (c, a, b)] {
            let [p, a, b] = [corner, left, right].map(|index| mesh.vertices[index as usize]);
            let a = sub(a, p);
            let b = sub(b, p);
            let length = norm(a) * norm(b);
            if length > 0.0 {
                *angles.entry(corner).or_default() +=
                    (dot(a, b) / length).clamp(-1.0, 1.0).acos().to_degrees();
            }
        }
    }
    let base = if up[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let u = cross(up, base);
    let wide = [u, cross(up, u)].into_iter().any(|axis| {
        let (lo, hi) =
            angles
                .keys()
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &index| {
                    let coordinate = dot(mesh.vertices[index as usize], axis);
                    (lo.min(coordinate), hi.max(coordinate))
                });
        hi - lo >= 50.0
    });
    if !wide {
        return;
    }
    let corners = angles
        .into_iter()
        .filter(|&(_, angle)| angle > 0.0 && angle <= 100.0)
        .collect::<Vec<_>>();
    if corners.is_empty() {
        return;
    }
    let examples = corners
        .iter()
        .take(4)
        .map(|&(index, _)| {
            let [x, y, _] = mesh.vertices[index as usize];
            format!("({x:.1}, {y:.1})")
        })
        .collect::<Vec<_>>()
        .join(", ");
    lines.push(format!(
        "WARN: BED CONTACT: {} sharp corner(s) (<= 100 deg) on the plate-contact face, e.g. {examples} -- sharp first-layer corners lift/warp; add a 45 deg chamfer or radius (threshold unverified: our own value; advice: Hubs).",
        corners.len()
    ));
}

// Numeric values are bounded by the validated geometry and sampling limits in this routine.
#[allow(clippy::cast_possible_truncation)]
fn print_bodies(mesh: &Mesh) -> (Vec<Mesh>, Vec<(Mesh, f64)>) {
    let (mut solids, cavities): (Vec<_>, Vec<_>) = mesh
        .split()
        .into_iter()
        .filter_map(|part| {
            let volume = part.metrics().volume;
            (volume != 0.0).then_some((part, volume))
        })
        .partition(|(_, volume)| *volume > 0.0);
    let containment: Vec<_> = solids
        .iter()
        .map(|(solid, _)| Containment::new(solid))
        .collect();
    for (cavity, _) in &cavities {
        let Some(&sample) = cavity.vertices.first() else {
            continue;
        };
        let Some(owner) = containment
            .iter()
            .enumerate()
            .filter(|(_, inside)| {
                inside
                    .as_ref()
                    .is_some_and(|inside| inside.contains(sample))
            })
            .min_by(|(a, _), (b, _)| solids[*a].1.total_cmp(&solids[*b].1))
            .map(|(index, _)| index)
        else {
            continue;
        };
        let solid = &mut solids[owner].0;
        if u32::try_from(solid.vertices.len() + cavity.vertices.len()).is_ok() {
            let first = solid.vertices.len() as u32;
            solid.vertices.extend_from_slice(&cavity.vertices);
            solid.faces.extend(
                cavity
                    .faces
                    .iter()
                    .map(|face| face.map(|index| first + index)),
            );
        }
    }
    (
        solids.into_iter().map(|(solid, _)| solid).collect(),
        cavities
            .into_iter()
            .map(|(mesh, volume)| (mesh, -volume))
            .collect(),
    )
}

fn surface_samples(mesh: &Mesh) -> Vec<Point> {
    let mut points = mesh.vertices.clone();
    points.extend(mesh.faces.iter().map(|face| {
        let [a, b, c] = face.map(|i| mesh.vertices[i as usize]);
        scale(
            [a[0] + b[0] + c[0], a[1] + b[1] + c[1], a[2] + b[2] + c[2]],
            1.0 / 3.0,
        )
    }));
    points
}

fn sampled_gap(a: &Mesh, b: &Mesh) -> Option<(f64, Point)> {
    let qa = QueryMesh::new(a).ok()?;
    let qb = QueryMesh::new(b).ok()?;
    let ca = Containment::new(a)?;
    let cb = Containment::new(b)?;
    let mut best: Option<(f64, Point)> = None;
    for (source, query, containment) in [(&a, &qb, &cb), (&b, &qa, &ca)] {
        for point in surface_samples(source) {
            if containment.contains(point) {
                return Some((0.0, point));
            }
            let hit = query
                .closest_point(&QueryPose::IDENTITY, point, false, None)
                .ok()??;
            let distance = norm(sub(hit.point, point));
            if best.is_none_or(|(current, _)| distance < current) {
                best = Some((distance, scale(add(point, hit.point), 0.5)));
            }
        }
    }
    best
}

fn add(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] + b[i])
}

fn inplace_gaps(solids: &[Mesh], near: f64) -> Vec<(f64, usize, usize, Point)> {
    let mut gaps = Vec::new();
    for i in 0..solids.len() {
        for j in i + 1..solids.len() {
            let (Some(a), Some(b)) = (bounds(&solids[i]), bounds(&solids[j])) else {
                continue;
            };
            if (0..3).any(|axis| a[1][axis] + near < b[0][axis] || b[1][axis] + near < a[0][axis]) {
                continue;
            }
            if let Some((gap, point)) = sampled_gap(&solids[i], &solids[j]) {
                gaps.push((gap, i, j, point));
            }
        }
    }
    gaps.sort_by(|a, b| a.0.total_cmp(&b.0));
    gaps
}

fn thickest_section(mesh: &Mesh, max_thick: f64) -> Option<(f64, Point, f64)> {
    thickest_section_with_mode(mesh, max_thick, true)
}

// Numeric values are bounded by the validated geometry and sampling limits in this routine.
#[allow(clippy::cast_possible_truncation)]
fn thickest_section_with_mode(
    mesh: &Mesh,
    max_thick: f64,
    parallel: bool,
) -> Option<(f64, Point, f64)> {
    let [lo, hi] = bounds(mesh)?;
    let extents = sub(hi, lo);
    let volume = extents.into_iter().product::<f64>();
    let pitch = (max_thick / 20.0).max((volume / MAX_THICK_SAMPLES as f64).cbrt());
    if !pitch.is_finite() || pitch <= 0.0 {
        return None;
    }
    let dims = extents.map(|span| ((span / pitch).ceil() as usize).max(1));
    if dims.into_iter().try_fold(1usize, usize::checked_mul)? > MAX_THICK_SAMPLES {
        return None;
    }
    let containment = Containment::new(mesh)?;
    let query = QueryMesh::new(mesh).ok()?;
    let count = dims[0] * dims[1] * dims[2];
    let voxel = |linear: usize| -> Result<Option<(f64, Point)>, ()> {
        let iz = linear % dims[2];
        let iy = (linear / dims[2]) % dims[1];
        let ix = linear / (dims[1] * dims[2]);
        let point = [
            lo[0] + (ix as f64 + 0.5) * pitch,
            lo[1] + (iy as f64 + 0.5) * pitch,
            lo[2] + (iz as f64 + 0.5) * pitch,
        ];
        if !containment.contains(point) {
            return Ok(None);
        }
        let hit = query
            .closest_point(&QueryPose::IDENTITY, point, false, None)
            .map_err(|_| ())?;
        let hit = hit.ok_or(())?;
        Ok(Some((2.0 * norm(sub(hit.point, point)), point)))
    };
    let results: Vec<_> = if !parallel || count < 2_000 {
        (0..count).map(voxel).collect()
    } else {
        (0..count)
            .into_par_iter()
            .with_min_len(256)
            .map(voxel)
            .collect()
    };
    let mut thickest = (0.0, [0.0; 3]);
    for result in results {
        if let Some((diameter, point)) = result.ok()?
            && diameter > thickest.0
        {
            thickest = (diameter, point);
        }
    }
    Some((thickest.0, thickest.1, pitch))
}

const MAX_DRAIN_SAMPLES: usize = 2_000_000;

fn is_convex(mesh: &Mesh) -> bool {
    let volume = mesh.metrics().volume;
    if volume == 0.0 || mesh.vertices.len().saturating_mul(mesh.faces.len()) > 20_000_000 {
        return false;
    }
    let Some([lo, hi]) = bounds(mesh) else {
        return false;
    };
    let tolerance = norm(sub(hi, lo)) * 1e-8;
    for face in &mesh.faces {
        let [a, b, c] = face.map(|i| mesh.vertices[i as usize]);
        let normal = cross(sub(b, a), sub(c, a));
        let length = norm(normal);
        if length == 0.0 {
            continue;
        }
        for &vertex in &mesh.vertices {
            let distance = dot(sub(vertex, a), normal) / length;
            if (volume > 0.0 && distance > tolerance) || (volume < 0.0 && distance < -tolerance) {
                return false;
            }
        }
    }
    true
}

/// A watertight solid extruded without taper along a cardinal axis has a
/// constant section, so any void path continues to both end caps. Prove this
/// from vertices and face normals before building the drain voxel grid.
fn is_cardinal_extrusion(mesh: &Mesh) -> bool {
    let Some([lo, hi]) = bounds(mesh) else {
        return false;
    };
    let spans = sub(hi, lo);
    let scale = norm(spans).max(1.0);
    let coordinate_scale = lo.into_iter().chain(hi).map(f64::abs).fold(1.0, f64::max);
    let tolerance = scale * 1e-8 + coordinate_scale * 64.0 * f64::EPSILON;
    for axis in 0..3 {
        if spans[axis] <= tolerance {
            continue;
        }
        if mesh.vertices.iter().any(|point| {
            (point[axis] - lo[axis]).abs() > tolerance && (point[axis] - hi[axis]).abs() > tolerance
        }) {
            continue;
        }
        let mut lower_cap = false;
        let mut upper_cap = false;
        let mut has_side = false;
        let mut valid = true;
        for face in &mesh.faces {
            let [a, b, c] = face.map(|index| mesh.vertices[index as usize]);
            let cap_low = [a, b, c]
                .iter()
                .all(|point| (point[axis] - lo[axis]).abs() <= tolerance);
            let cap_high = [a, b, c]
                .iter()
                .all(|point| (point[axis] - hi[axis]).abs() <= tolerance);
            if cap_low {
                lower_cap = true;
                continue;
            }
            if cap_high {
                upper_cap = true;
                continue;
            }
            let normal = cross(sub(b, a), sub(c, a));
            let length = norm(normal);
            if length == 0.0 || normal[axis].abs() > 1e-8 * length {
                valid = false;
                break;
            }
            has_side = true;
        }
        if valid && lower_cap && upper_cap && has_side {
            return true;
        }
    }
    false
}

/// Grid voxels for the refinement pass that only runs when the first pass is undecided.
const MAX_DRAIN_REFINE_SAMPLES: usize = 16_000_000;

/// Result of the drain-path voxel check for one solid.
#[derive(Debug, Default)]
struct Drain {
    /// Definitely trapped: (core count, volume mm^3, point near the largest core, voxel pitch).
    trapped: Option<(usize, f64, Point, f64)>,
    /// A core whose best drain route is within voxel resolution of the drain size:
    /// (point near it, voxel pitch).
    undecided: Option<(Point, f64)>,
    /// The grid could not be built within the voxel budget.
    unresolved: bool,
}

/// Decide whether every cavity core can be drained by a spherical probe of `diameter`.
///
/// One distance field `d` (voxel centre to surface, capped) and one widest-path pass give,
/// per outside voxel, `w`: the best bottleneck clearance over 26-connected voxel routes to
/// the grid border. With `h` the voxel half-diagonal (distance is 1-Lipschitz), for a probe
/// radius `rho` a voxel is a core when `d >= rho + 2h`, a real `rho` route exists if
/// `w >= rho + h`, and none exists if `w < rho - h`. A core is reported for every
/// `rho <= min(diameter/2, part min extent/2)`, so a cavity thinner than the drain is
/// still caught when its opening is narrower than both the drain and the cavity.
/// A core with no proof either way is `undecided`, never a pass; one finer pass is tried.
///
/// shortcut: the undecided band is about `[3.5 - 2h, 3.5 + 4h]` mm of drain width
/// (h = 0.12 mm after refinement on a 30 mm part), so 3.5-3.9 mm vents stay undecided;
/// upgrade to a narrow-band or octree refinement if borderline vents must be decided.
// Numeric values are bounded by the validated geometry and sampling limits in this routine.
#[allow(clippy::cast_possible_truncation)]
fn restricted_drain(mesh: &Mesh, diameter: f64, shared_query: Option<&QueryMesh>) -> Drain {
    let unresolved = Drain {
        unresolved: true,
        ..Drain::default()
    };
    let Some([lo, hi]) = bounds(mesh) else {
        return unresolved;
    };
    if is_cardinal_extrusion(mesh) || is_convex(mesh) {
        return Drain::default();
    }
    let extents = sub(hi, lo);
    let radius = diameter / 2.0;
    // A cavity of a part never holds a ball wider than the part's thinnest extent.
    let max_rho = radius.min(extents.into_iter().fold(f64::INFINITY, f64::min) / 2.0);
    let layout = |pitch: f64| {
        let h = 3.0_f64.sqrt() / 2.0 * pitch;
        let pad = radius + 2.0 * h + pitch;
        let dims = extents.map(|span| ((span + 2.0 * pad) / pitch).ceil() as usize);
        let count = dims.into_iter().try_fold(1usize, usize::checked_mul);
        (dims, pad, h, count)
    };
    let fit = |min_pitch: f64, budget: usize| {
        let padded = extents.map(|span| span + diameter + 8.0 * min_pitch);
        let mut pitch = min_pitch.max((padded.into_iter().product::<f64>() / budget as f64).cbrt());
        while layout(pitch).3.is_none_or(|count| count > budget) {
            pitch *= 1.03;
        }
        pitch
    };
    let pitch = fit(diameter / 28.0, MAX_DRAIN_SAMPLES);
    if pitch > diameter / 8.0 {
        return unresolved;
    }
    let Some(contains) = Containment::new(mesh) else {
        return unresolved;
    };
    let owned_query;
    let query = if let Some(query) = shared_query {
        query
    } else {
        let Ok(built) = QueryMesh::new(mesh) else {
            return unresolved;
        };
        owned_query = built;
        &owned_query
    };
    let pass = |pitch: f64| -> Option<Drain> {
        let (dims, pad, h, count) = layout(pitch);
        let count = count?;
        let index = |x: usize, y: usize, z: usize| (x * dims[1] + y) * dims[2] + z;
        let coords = |i: usize| {
            (
                i / (dims[1] * dims[2]),
                (i / dims[2]) % dims[1],
                i % dims[2],
            )
        };
        let point = |i: usize| {
            let (x, y, z) = coords(i);
            [
                lo[0] - pad + (x as f64 + 0.5) * pitch,
                lo[1] - pad + (y as f64 + 0.5) * pitch,
                lo[2] - pad + (z as f64 + 0.5) * pitch,
            ]
        };
        let neighbours = |i: usize, visit: &mut dyn FnMut(usize)| {
            let (x, y, z) = coords(i);
            for nx in x.saturating_sub(1)..=(x + 1).min(dims[0] - 1) {
                for ny in y.saturating_sub(1)..=(y + 1).min(dims[1] - 1) {
                    for nz in z.saturating_sub(1)..=(z + 1).min(dims[2] - 1) {
                        let j = index(nx, ny, nz);
                        if j != i {
                            visit(j);
                        }
                    }
                }
            }
        };
        // Decisions only compare clearance up to rho + 2h, so the field is capped there.
        let limit = radius + 2.0 * h;
        let distance = |i: usize| -> f32 {
            let p = point(i);
            match query.closest_point(&QueryPose::IDENTITY, p, false, Some(limit)) {
                Ok(Some(hit)) => norm(sub(hit.point, p)).min(limit) as f32,
                // A bounded query finds no surface within the limit: ample clearance.
                Ok(None) => limit as f32,
                Err(_) => f32::NAN,
            }
        };
        let parallel_map = |items: Vec<usize>, f: &(dyn Fn(usize) -> f32 + Sync)| -> Vec<f32> {
            if items.len() < 2_000 {
                items.into_iter().map(f).collect()
            } else {
                items.into_par_iter().with_min_len(256).map(f).collect()
            }
        };
        let raw = parallel_map((0..count).collect(), &distance);
        if raw.iter().any(|d| d.is_nan()) {
            return None;
        }
        // Inside/outside (1 = outside, 2 = inside): a voxel shares the side of a neighbour
        // whose surface-free ball reaches it, so the costly winding query runs only next to
        // the surface. Border voxels lie in the padding, outside.
        let reach = (3.0_f64.sqrt() * pitch) as f32;
        let mut side = vec![0u8; count];
        let mut queue: Vec<usize> = Vec::new();
        let spread = |side: &mut Vec<u8>, queue: &mut Vec<usize>| {
            while let Some(a) = queue.pop() {
                let s = side[a];
                neighbours(a, &mut |b| {
                    if side[b] == 0 && raw[a].max(raw[b]) > reach {
                        side[b] = s;
                        queue.push(b);
                    }
                });
            }
        };
        for (i, s) in side.iter_mut().enumerate() {
            let (x, y, z) = coords(i);
            if x == 0
                || y == 0
                || z == 0
                || x + 1 == dims[0]
                || y + 1 == dims[1]
                || z + 1 == dims[2]
            {
                *s = 1;
                queue.push(i);
            }
        }
        spread(&mut side, &mut queue);
        let classify = |i: usize| {
            if contains.contains(point(i)) {
                2.0
            } else {
                1.0
            }
        };
        let near: Vec<usize> = (0..count)
            .filter(|&i| side[i] == 0 && raw[i] <= reach)
            .collect();
        for (i, s) in near.clone().into_iter().zip(parallel_map(near, &classify)) {
            side[i] = s as u8;
            queue.push(i);
        }
        spread(&mut side, &mut queue);
        for i in 0..count {
            if side[i] == 0 {
                side[i] = classify(i) as u8;
                queue.push(i);
                spread(&mut side, &mut queue);
            }
        }
        let dist: Vec<f32> = (0..count)
            .map(|i| if side[i] == 2 { -1.0 } else { raw[i] })
            .collect();
        // Widest path from the border: width[i] = best bottleneck clearance of any route out.
        // Non-negative f32 bit patterns order like their values.
        let mut width = vec![f32::NEG_INFINITY; count];
        let mut heap = std::collections::BinaryHeap::new();
        for (i, &d) in dist.iter().enumerate() {
            let (x, y, z) = coords(i);
            let border = x == 0
                || y == 0
                || z == 0
                || x + 1 == dims[0]
                || y + 1 == dims[1]
                || z + 1 == dims[2];
            if border && d >= 0.0 {
                width[i] = d;
                heap.push((d.to_bits(), i));
            }
        }
        while let Some((bits, i)) = heap.pop() {
            let w = f32::from_bits(bits);
            if w < width[i] {
                continue;
            }
            neighbours(i, &mut |j| {
                let candidate = w.min(dist[j]);
                if dist[j] >= 0.0 && candidate > width[j] {
                    width[j] = candidate;
                    heap.push((candidate.to_bits(), j));
                }
            });
        }
        let h32 = h as f32;
        let cap = |i: usize| (dist[i] - 2.0 * h32).min(max_rho as f32);
        let trapped: Vec<bool> = (0..count)
            .map(|i| cap(i) > 0.0 && width[i] + h32 < cap(i))
            .collect();
        let mut undecided: Option<(f32, usize)> = None;
        for i in 0..count {
            if cap(i) > 0.0
                && !trapped[i]
                && width[i] - h32 < cap(i)
                && undecided.is_none_or(|(d, _)| dist[i] > d)
            {
                undecided = Some((dist[i], i));
            }
        }
        let mut seen = vec![false; count];
        let mut core_count = 0usize;
        let mut total_voxels = 0usize;
        let mut largest_size = 0usize;
        let mut centre = [0.0; 3];
        for seed in 0..count {
            if !trapped[seed] || seen[seed] {
                continue;
            }
            core_count += 1;
            seen[seed] = true;
            let mut component = vec![seed];
            let mut component_size = 0usize;
            let mut component_centre = [0.0; 3];
            while let Some(i) = component.pop() {
                component_size += 1;
                component_centre = add(component_centre, point(i));
                neighbours(i, &mut |j| {
                    if trapped[j] && !seen[j] {
                        seen[j] = true;
                        component.push(j);
                    }
                });
            }
            total_voxels += component_size;
            if component_size > largest_size {
                largest_size = component_size;
                centre = scale(component_centre, 1.0 / component_size as f64);
            }
        }
        Some(Drain {
            trapped: (core_count > 0).then(|| {
                (
                    core_count,
                    total_voxels as f64 * pitch.powi(3),
                    centre,
                    pitch,
                )
            }),
            undecided: undecided.map(|(_, i)| (point(i), pitch)),
            unresolved: false,
        })
    };
    let Some(coarse) = pass(pitch) else {
        return unresolved;
    };
    if coarse.trapped.is_some() || coarse.undecided.is_none() {
        return coarse;
    }
    let fine = fit(pitch / 2.0, MAX_DRAIN_REFINE_SAMPLES);
    if fine > pitch * 0.9 {
        return coarse;
    }
    pass(fine).unwrap_or(coarse)
}

pub fn run(
    stl: &Path,
    axis: Point,
    overhang_deg: f64,
    nozzle: f64,
    min_wall: Option<f64>,
    wall_samples: usize,
    baseplate_eps: f64,
) -> Outcome {
    run_with_options(
        stl,
        axis,
        overhang_deg,
        nozzle,
        min_wall,
        wall_samples,
        baseplate_eps,
        PrintabilityOptions::default(),
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "These independent contract and solver inputs mirror the call-site data model."
)]
pub fn run_with_options(
    stl: &Path,
    axis: Point,
    overhang_deg: f64,
    nozzle: f64,
    min_wall: Option<f64>,
    wall_samples: usize,
    baseplate_eps: f64,
    options: PrintabilityOptions,
) -> Outcome {
    run_with_assets(
        stl,
        axis,
        overhang_deg,
        nozzle,
        min_wall,
        wall_samples,
        baseplate_eps,
        options,
        None,
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "These independent contract and solver inputs mirror the call-site data model."
)]
pub(crate) fn run_with_assets(
    stl: &Path,
    axis: Point,
    overhang_deg: f64,
    nozzle: f64,
    min_wall: Option<f64>,
    wall_samples: usize,
    baseplate_eps: f64,
    options: PrintabilityOptions,
    assets: Option<&crate::mesh_assets::MeshAssets>,
) -> Outcome {
    if !stl.is_file() {
        return usage(format!("error: {} not found", stl.display()));
    }
    if options
        .inplace_gap
        .is_some_and(|value| num::nonneg(value, "").is_err())
        || options
            .max_thick
            .is_some_and(|value| num::positive(value, "").is_err())
    {
        return usage("error: --inplace-gap must be finite and nonnegative; --max-thick must be finite and positive".into());
    }
    let axis_length = norm(axis);
    if !axis_length.is_finite() || axis_length == 0.0 {
        return usage("error: --build-axis must be a nonzero finite vector".into());
    }
    let layer = options.layer.unwrap_or(0.2);
    if num::in_range(layer, "", 0.01, f64::MAX).is_err() {
        return usage("error: --layer must be finite and at least 0.01 mm".into());
    }
    // A NaN threshold makes every `<` comparison false and silently passes the check.
    if num::in_range(overhang_deg, "", 0.0, 90.0).is_err() {
        return usage(
            "error: --overhang-deg must be between 0 and 90 (90 turns the check off)".into(),
        );
    }
    if num::positive(nozzle, "").is_err() {
        return usage("error: --nozzle-d must be finite and positive".into());
    }
    if min_wall.is_some_and(|value| num::nonneg(value, "").is_err()) {
        return usage("error: --min-wall must be finite and nonnegative".into());
    }
    if num::nonneg(baseplate_eps, "").is_err() {
        return usage("error: --baseplate-eps must be finite and nonnegative".into());
    }
    if options
        .bed
        .is_some_and(|bed| bed.iter().any(|v| num::positive(*v, "").is_err()))
    {
        return usage("error: --bed values must be finite and positive".into());
    }
    let decoded;
    let mesh = if let Some(mesh) = assets.and_then(|assets| assets.get(stl)) {
        mesh
    } else {
        decoded = match scad_mesh::load(stl) {
            Ok(m) => m,
            Err(e) => return usage(format!("ERROR: cannot load mesh {}: {e}", stl.display())),
        };
        &decoded
    };
    if mesh.faces.is_empty() {
        return usage(format!("ERROR: {} contains no geometry.", stl.display()));
    }
    let fs = faces(mesh);
    let min_wall = min_wall.unwrap_or(2.0 * nozzle);
    let mut lines = Vec::new();
    let mut failures = Vec::new();
    let mut degraded = false;
    let mut records = Vec::new();
    let topology = mesh.topology();
    let watertight = topology.is_watertight;
    if !watertight {
        lines.push(format!("DEGRADED: {} is not watertight -- overhang area is still measured (face-normal based, doesn't need watertightness), but wall-thickness ray-casting on it is unreliable.",stl.display()));
        degraded = true;
    } else if !topology.is_winding_consistent {
        lines.push(format!("DEGRADED: {} has inconsistent face winding -- flipped face normals make the overhang and wall-thickness results unreliable.",stl.display()));
        degraded = true;
    }
    report_build_volume(
        build_extents(mesh, axis),
        options.bed,
        &mut lines,
        &mut failures,
    );
    let up = scale(axis, 1.0 / axis_length);
    let overhang = p38_overhang::analyze(mesh, &fs, up, overhang_deg, baseplate_eps);
    report_overhang(&overhang, axis, overhang_deg, &mut lines, &mut failures);
    let overhang_verdict = if overhang.regions.is_empty() {
        Judged::Pass
    } else {
        Judged::Fail
    };
    let overhang_value = overhang.worst_angle.unwrap_or(90.0);
    append_record(
        &mut records,
        &record(
            "printability overhang",
            overhang_verdict,
            EvidenceClass::Sampled,
            stl,
            Some(measured(
                overhang_value,
                0.0,
                "deg",
                overhang_deg,
                Sense::AtLeast,
                &format!("face-normal evaluation over {} mesh faces", fs.len()),
            )),
            vec![
                format!("overhang evaluated on {} mesh faces", fs.len()),
                "build axis supplied by caller".into(),
            ],
        ),
    );
    if overhang_deg < 90.0 && overhang.regions.is_empty() {
        match p38_layers::analyze(mesh, up, overhang_deg, layer) {
            Ok(Some(failure)) => {
                let [x, y] = failure.center;
                failures.push(format!(
                    "UNSUPPORTED LAYER: {:.1} mm^2 of the layer at height {:.2} (near {x:.1}, {y:.1} in build coordinates) is neither on the plate nor within {overhang_deg:.0} deg / a {BRIDGE_MAX_MM} mm bridge carried on two sides -- it starts printing in air (face normals missed it). Hint: add support, a 45 deg slope from the part below, or reorient.",
                    failure.area, failure.height
                ));
            }
            Ok(None) => {}
            Err(error) => {
                lines.push(format!(
                    "DEGRADED: layer support could not be measured ({error})."
                ));
                degraded = true;
            }
        }
    }
    let shared_query = if watertight || !overhang.kept_faces.is_empty() {
        assets
            .map_or_else(
                || QueryMesh::new(mesh).map(std::rc::Rc::new),
                |assets| assets.query(stl, mesh),
            )
            .ok()
    } else {
        None
    };
    if !overhang.kept_faces.is_empty() {
        let volume = shared_query
            .as_deref()
            .ok_or_else(|| "mesh ray query unavailable".to_owned())
            .and_then(|query| {
                p38_advisories::support_volume(mesh, &fs, &overhang.kept_faces, up, query)
            });
        match volume {
            Ok(volume) => lines.push(format!(
                "INFO: SUPPORT VOLUME: about {volume:.0} mm^3 of support under the flagged overhang region(s), down to the plate or the part below (estimate: centroid columns; informational only)."
            )),
            Err(error) => {
                lines.push(format!("DEGRADED: support volume could not be measured ({error})."));
                degraded = true;
            }
        }
    }
    report_knife_edges(mesh, &fs, &mut lines);
    let stairs = p38_advisories::stair_steps(mesh, &fs, up, layer);
    if let Some(stair) = stairs.first() {
        let [x, y, z] = stair.center;
        let layer = crate::scad_render::significant(layer, 6);
        lines.push(format!(
            "INFO: STAIR STEPPING: {} up-facing slope region(s) under 20 deg from horizontal at layer {layer} mm; largest {:.1} mm^2 at ({x:.1}, {y:.1}, {z:.1}), {:.1} deg, step width {:.1} mm, cusp {:.2} mm (threshold unverified; informational only).",
            stairs.len(), stair.area, stair.angle, stair.step, stair.cusp
        ));
    }
    report_bed_contact(mesh, &fs, up, baseplate_eps, &mut lines);
    if watertight {
        let (min_t, n, below, misses) =
            thickness(shared_query.as_deref(), &fs, min_wall, wall_samples);
        if let Some(t) = min_t {
            let verdict = if below > 0 {
                Judged::Fail
            } else {
                Judged::Pass
            };
            append_record(
                &mut records,
                &record(
                    "printability wall thickness",
                    verdict,
                    EvidenceClass::Sampled,
                    stl,
                    Some(measured(
                        t,
                        0.0,
                        "mm",
                        min_wall,
                        Sense::AtLeast,
                        &format!("minimum of {n} sampled face ray casts; {misses} misses"),
                    )),
                    vec![format!("{n} face samples requested, {misses} ray misses")],
                ),
            );
        } else {
            append_record(
                &mut records,
                &record(
                    "printability wall thickness",
                    Judged::Inconclusive,
                    EvidenceClass::Sampled,
                    stl,
                    None,
                    vec![format!("{n} face samples requested; no valid ray hits")],
                ),
            );
        }
        if let Some(t) = min_t {
            lines.push(format!("Wall thickness: min {t:.3} mm found across {n} sample(s) ({below} below {min_wall:.2} mm threshold, {misses} ray miss(es))."));
            if below > 0 {
                failures.push(format!("THIN WALL: minimum measured thickness {t:.3} mm < required {min_wall:.2} mm ({below}/{n} sample(s) below threshold) -- likely to fail or warp during printing. Hint: thicken the wall in the part's .scad to at least {min_wall:.2} mm, or lower the wall limit only if the printer can hold it."));
            }
            if misses as f64 > n as f64 * 0.1 {
                lines.push(format!("DEGRADED: {misses}/{n} wall-thickness rays missed entirely -- results may be incomplete."));
                degraded = true;
            }
        } else {
            lines.push(format!("DEGRADED: wall-thickness ray-cast produced no valid hits out of {n} sample(s) -- treat as not checked."));
            degraded = true;
        }
    } else {
        lines.push("Wall thickness: SKIPPED (mesh not watertight).".into());
    }

    if watertight {
        let (solids, cavities) = print_bodies(mesh);
        if !cavities.is_empty() {
            let total = cavities.iter().map(|(_, volume)| volume).sum::<f64>();
            let largest = cavities
                .iter()
                .map(|(_, volume)| *volume)
                .fold(0.0, f64::max);
            let mut center = [0.0; 3];
            if let Some((cavity, _)) = cavities.first()
                && let Some([lo, hi]) = bounds(cavity)
            {
                center = scale(add(lo, hi), 0.5);
            }
            let noun = if cavities.len() == 1 {
                "cavity"
            } else {
                "cavities"
            };
            let message = format!(
                "TRAPPED VOLUME: {} closed {noun}, {total:.1} mm^3 (largest {largest:.1} mm^3; one near ({:.1}, {:.1}, {:.1})) with no path out",
                cavities.len(),
                center[0],
                center[1],
                center[2]
            );
            if options.process == PrintProcess::Fdm {
                lines.push(format!("WARN: {message} -- FDM prints it closed, but support inside it can never be removed."));
            } else {
                failures.push(format!("{message} -- uncured resin/unsintered powder stays inside ({}). Hint: add at least one drain hole of >= {} mm per cavity (two help it vent and rinse), or make the part solid.", options.process.name(), DRAIN_HOLE_MM));
            }
        }
        if cavities.is_empty() {
            for solid in &solids {
                let reusable = (solids.len() == 1)
                    .then_some(shared_query.as_deref())
                    .flatten();
                let drain = restricted_drain(solid, DRAIN_HOLE_MM, reusable);
                if let Some((_, _, _, pitch)) = drain.trapped {
                    let mut drain_record = record(
                        "printability drain path",
                        Judged::Fail,
                        EvidenceClass::Bounded,
                        stl,
                        Some(measured(
                            DRAIN_HOLE_MM,
                            2.0 * 3.0_f64.sqrt() * pitch,
                            "mm",
                            DRAIN_HOLE_MM,
                            Sense::AtLeast,
                            &format!("proven voxel route bound; voxel pitch {pitch:.6} mm"),
                        )),
                        vec![format!("voxel pitch {pitch:.6} mm; proven trapped core")],
                    );
                    if let Some(interval) = drain_record
                        .measured
                        .as_mut()
                        .and_then(|m| m.uncertainty.as_mut())
                    {
                        interval.bound = Bound::Proven;
                    }
                    append_record(&mut records, &drain_record);
                } else if let Some((_, pitch)) = drain.undecided {
                    append_record(
                        &mut records,
                        &record(
                            "printability drain path",
                            Judged::Inconclusive,
                            EvidenceClass::Sampled,
                            stl,
                            Some(measured(
                                DRAIN_HOLE_MM,
                                2.0 * 3.0_f64.sqrt() * pitch,
                                "mm",
                                DRAIN_HOLE_MM,
                                Sense::AtLeast,
                                &format!("voxel route sampling; voxel pitch {pitch:.6} mm"),
                            )),
                            vec![format!(
                                "voxel pitch {pitch:.6} mm; route is within voxel resolution"
                            )],
                        ),
                    );
                }
                if let Some((point, pitch)) = drain.undecided
                    && drain.trapped.is_none()
                {
                    let message = format!(
                        "UNDECIDED DRAIN: a cavity core near ({:.1}, {:.1}, {:.1}) drains only through a path whose width is within voxel resolution of {DRAIN_HOLE_MM} mm (voxel pitch {pitch:.2} mm). Hint: widen the drain to at least {:.1} mm to decide it.",
                        point[0],
                        point[1],
                        point[2],
                        DRAIN_HOLE_MM + 2.0 * 3.0_f64.sqrt() * pitch
                    );
                    if options.process == PrintProcess::Fdm {
                        lines.push(format!("WARN: {message}"));
                    } else {
                        lines.push(format!(
                            "{message} Treat as not checked ({}).",
                            options.process.name()
                        ));
                        degraded = true;
                    }
                }
                if drain.unresolved {
                    lines.push("Drain paths: SKIPPED (model exceeds the voxel budget at useful drain resolution).".into());
                    if options.process != PrintProcess::Fdm {
                        degraded = true;
                    }
                }
                if let Some((count, volume, point, pitch)) = drain.trapped {
                    let message = format!(
                        "TRAPPED VOLUME: {count} cavity core(s), {volume:.1} mm^3 (one near ({:.1}, {:.1}, {:.1})), without a path for a {DRAIN_HOLE_MM} mm drain (voxel pitch {pitch:.2} mm)",
                        point[0], point[1], point[2]
                    );
                    let hint = format!(
                        "Hint: widen a drain path to at least {DRAIN_HOLE_MM} mm or remove the cavity."
                    );
                    if options.process == PrintProcess::Fdm {
                        lines.push(format!(
                            "WARN: {message} -- internal support can be difficult to remove. {hint}"
                        ));
                    } else {
                        failures.push(format!(
                            "{message} -- trapped resin or powder ({}). {hint}",
                            options.process.name()
                        ));
                    }
                }
            }
        }
        let gap = options
            .inplace_gap
            .unwrap_or_else(|| options.process.default_gap());
        if solids.len() > 1 {
            let gaps = inplace_gaps(&solids, gap + 1.0);
            lines.push(format!(
                "In-place gap: {} bodies, {} (limit {} mm, {}{}).",
                solids.len(),
                gaps.first().map_or_else(
                    || format!("all > {} mm apart", gap + 1.0),
                    |(g, _, _, _)| format!("min {g:.2} mm")
                ),
                gap,
                options.process.name(),
                if options.inplace_gap.is_some() {
                    ""
                } else {
                    " default"
                }
            ));
            for (g, i, j, point) in gaps.into_iter().filter(|(g, _, _, _)| *g < gap) {
                failures.push(format!("IN-PLACE GAP: bodies {} and {} printed together are {g:.2} mm < {} mm apart near ({:.1}, {:.1}, {:.1}) -- they fuse into one. Hint: widen the clearance to at least {} mm in the .scad, or pass the gap your printer holds (--inplace-gap) after a test print.", i + 1, j + 1, gap, point[0], point[1], point[2], gap));
            }
        }
        if let Some(max_thick) = options.max_thick {
            match thickest_section(mesh, max_thick) {
                Some((thick, point, pitch)) => {
                    lines.push(format!("Thick section: max {thick:.2} mm (inscribed ball, voxel {pitch:.2} mm) vs limit {} mm.", max_thick));
                    if thick > max_thick {
                        failures.push(format!("THICK SECTION: solid {thick:.1} mm thick near ({:.1}, {:.1}, {:.1}) > --max-thick {} mm (largest inscribed ball, +-{pitch:.2} mm). Hint: hollow or core it out, or split the section.", point[0], point[1], point[2], max_thick));
                    }
                }
                None => {
                    degraded = true;
                    lines.push("DEGRADED: thick-section sampling could not be completed -- treat as not checked.".into());
                }
            }
        }
    } else if options.max_thick.is_some() {
        lines.push(
            "Thick section / trapped volume / in-place gap: SKIPPED (mesh not watertight).".into(),
        );
    }
    if !failures.is_empty() {
        lines.push(format!(
            "FAIL: {}:",
            stl.file_name().and_then(|n| n.to_str()).unwrap_or("part")
        ));
        lines.extend(failures.into_iter().map(|f| format!("  - {f}")));
        lines.push("Fix by changing wall thickness or print orientation at the source -- do not loosen --overhang-deg/--min-wall just to silence a real printability problem.".into());
        return Outcome {
            json: Some(json!({"records":records})),
            ..Outcome::new(Verdict::Fail, lines)
        };
    }
    if degraded {
        lines.push(
            "DEGRADED: no failures found, but some results are unreliable. Treat as not checked."
                .into(),
        );
        return Outcome {
            json: Some(json!({"records":records})),
            ..Outcome::new(Verdict::Degraded("printability incomplete".into()), lines)
        };
    }
    lines.push("OK: no overhang or thin-wall violation found.".into());
    Outcome {
        json: Some(json!({"records":records})),
        ..Outcome::new(Verdict::Pass, lines)
    }
}

#[cfg(test)]
mod tests {
    use super::Face;
    use super::samples;
    use super::{PrintProcess, inplace_gaps, print_bodies, thickest_section};
    use scad_core::Verdict;
    use scad_mesh::Mesh;
    use std::path::Path;

    #[test]
    fn printability_records_include_pass_fail_and_missing_hash_inconclusive() {
        use scad_core::record::{EvidenceClass, Geometry, Judged, Record};
        use serde_json::Value;

        let stl =
            std::env::temp_dir().join(format!("printability-record-{}.stl", std::process::id()));
        std::fs::write(&stl, b"fixture").unwrap();
        let pass = super::record(
            "printability wall thickness",
            Judged::Pass,
            EvidenceClass::Sampled,
            &stl,
            Some(super::measured(
                1.0,
                0.0,
                "mm",
                0.8,
                scad_core::record::Sense::AtLeast,
                "2 face samples",
            )),
            vec!["2 face samples".into()],
        );
        let fail = super::record(
            "printability overhang",
            Judged::Fail,
            EvidenceClass::Sampled,
            &stl,
            Some(super::measured(
                30.0,
                0.0,
                "deg",
                45.0,
                scad_core::record::Sense::AtLeast,
                "4 face samples",
            )),
            vec!["4 face samples".into()],
        );
        let mut records = Vec::<Value>::new();
        super::append_record(&mut records, &pass);
        super::append_record(&mut records, &fail);
        assert_eq!(records[0]["verdict"], "PASS");
        assert_eq!(records[0]["evidence_class"], "SAMPLED");
        assert_eq!(records[0]["checker_version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(
            records[0]["derived_from"]["geometry"][0]["sha256"]
                .as_str()
                .unwrap()
                .len(),
            64
        );
        assert_eq!(records[0]["environment"]["openscad"], Value::Null);
        assert_eq!(records[0]["environment"]["libs_lock_sha256"], Value::Null);
        assert_eq!(records[1]["verdict"], "FAIL");
        assert_eq!(records[1]["evidence_class"], "SAMPLED");

        let mut missing = Record::new(
            "printability missing hash",
            "printability",
            env!("CARGO_PKG_VERSION"),
            Judged::Pass,
            EvidenceClass::Sampled,
        );
        missing.derived_from.geometry.push(Geometry {
            path: stl.display().to_string(),
            sha256: None,
            repaired: false,
        });
        super::append_record(&mut records, &missing);
        assert_eq!(records[2]["verdict"], "INCONCLUSIVE");
        assert!(records[2]["derived_from"]["geometry"][0]["sha256"].is_null());
        let _ = std::fs::remove_file(stl);
    }

    #[test]
    fn printability_numpy_choice_rng_matches_pinned_default_rng() {
        let ids = samples(2048, 1500);
        assert_eq!(ids.len(), 1500);
        assert_eq!(ids[0], 1950);
        assert_eq!(ids[1], 221);
        assert_eq!(ids[2], 707);
        assert_eq!(ids.iter().sum::<usize>(), 1_544_007);
    }

    #[test]
    fn bridges_fail_only_when_the_span_exceeds_the_limit() {
        let overhang = super::p38_overhang::Overhang {
            total_down_area: 40.0,
            worst_angle: Some(0.0),
            regions: Vec::new(),
            bridges: vec![(20.0, 5.0, [0.0; 3]), (20.0, 5.5, [0.0; 3])],
            small: 0,
            arcs: 0,
            kept_faces: Vec::new(),
        };
        let mut lines = Vec::new();
        let mut failures = Vec::new();
        super::report_overhang(&overhang, [0.0, 0.0, 1.0], 45.0, &mut lines, &mut failures);
        assert!(lines.iter().any(|line| line.ends_with("ok (<= 5 mm)")));
        assert_eq!(failures.len(), 1);
        assert!(failures[0].contains("spans 5.5 mm > 5 mm"));
    }

    #[test]
    fn printability_degraded_and_usage_paths_are_covered() {
        let fs = [Face {
            center: [0.0, 0.0, 1.0],
            normal: [0.0, 0.0, -1.0],
            area: 1.0,
        }];
        let overhang =
            super::p38_overhang::analyze(&Mesh::default(), &fs, [0.0, 0.0, 1.0], 45.0, 0.05);
        assert!(overhang.regions.is_empty());
        assert_eq!(overhang.total_down_area, 0.0);
        assert_eq!(overhang.worst_angle, None);
        let result = super::run(
            Path::new("missing-printability.stl"),
            [0.0, 0.0, 1.0],
            45.0,
            0.4,
            None,
            1500,
            0.05,
        );
        assert!(matches!(result.verdict, Verdict::Usage(_)));

        let path =
            std::env::temp_dir().join(format!("printability-open-{}.stl", std::process::id()));
        let triangle = "solid open\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid open\n";
        let written = std::fs::write(&path, triangle);
        assert!(written.is_ok());
        let degraded = super::run(&path, [0.0, 0.0, 1.0], 45.0, 0.4, None, 1500, 0.05);
        // NaN/out-of-range thresholds silently disabled checks before (adversarial review 2026-12-05).
        let bad = [
            (f64::NAN, 0.4, None, 0.05),
            (90.5, 0.4, None, 0.05),
            (-1.0, 0.4, None, 0.05),
            (45.0, f64::NAN, None, 0.05),
            (45.0, 0.0, None, 0.05),
            (45.0, 0.4, Some(f64::NAN), 0.05),
            (45.0, 0.4, Some(-1.0), 0.05),
            (45.0, 0.4, None, f64::NAN),
        ];
        for (deg, nozzle, wall, eps) in bad {
            let r = super::run(&path, [0.0, 0.0, 1.0], deg, nozzle, wall, 1500, eps);
            assert!(
                matches!(r.verdict, Verdict::Usage(_)),
                "{deg} {nozzle} {wall:?} {eps} must be a usage error"
            );
        }
        let bed = super::PrintabilityOptions {
            bed: Some([f64::INFINITY, 200.0, 200.0]),
            ..Default::default()
        };
        let r = super::run_with_options(&path, [0.0, 0.0, 1.0], 45.0, 0.4, None, 1500, 0.05, bed);
        assert!(matches!(r.verdict, Verdict::Usage(_)), "infinite bed");
        // A 1e-300 mm layer used to loop for ever over layer slices.
        let thin = super::PrintabilityOptions {
            layer: Some(1e-300),
            ..Default::default()
        };
        let r = super::run_with_options(&path, [0.0, 0.0, 1.0], 45.0, 0.4, None, 1500, 0.05, thin);
        assert!(matches!(r.verdict, Verdict::Usage(_)), "sub-0.01 mm layer");
        let removed = std::fs::remove_file(&path);
        assert!(removed.is_ok());
        assert!(matches!(degraded.verdict, Verdict::Degraded(_)));
    }

    // Thingi10K 103081 (closed, 6 misoriented edges) PASSed: flipped faces invert the
    // face-normal overhang test, so inconsistent winding is not checked (bench/external).
    #[test]
    fn inconsistent_winding_is_degraded_not_pass() {
        let mut mesh = cube([0.0; 3], [10.0; 3], false);
        mesh.faces[6] = [1, 6, 2]; // one side triangle flipped: closed but not oriented

        let path =
            std::env::temp_dir().join(format!("printability-winding-{}.stl", std::process::id()));
        let written = std::fs::File::create(&path)
            .and_then(|mut file| scad_mesh::write_stl(&mut file, &mesh));
        assert!(written.is_ok());
        let result = super::run(&path, [0.0, 0.0, 1.0], 45.0, 0.4, None, 1500, 0.05);
        let removed = std::fs::remove_file(&path);
        assert!(removed.is_ok());
        assert!(
            matches!(result.verdict, Verdict::Degraded(_)),
            "{:?} {:?}",
            result.verdict,
            result.lines
        );
    }

    fn cube(lo: [f64; 3], hi: [f64; 3], reverse: bool) -> Mesh {
        let vertices = vec![
            [lo[0], lo[1], lo[2]],
            [hi[0], lo[1], lo[2]],
            [hi[0], hi[1], lo[2]],
            [lo[0], hi[1], lo[2]],
            [lo[0], lo[1], hi[2]],
            [hi[0], lo[1], hi[2]],
            [hi[0], hi[1], hi[2]],
            [lo[0], hi[1], hi[2]],
        ];
        let outward = [
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ];
        let faces = outward
            .into_iter()
            .map(|face| {
                if reverse {
                    [face[0], face[2], face[1]]
                } else {
                    face
                }
            })
            .collect();
        Mesh { vertices, faces }
    }

    fn extruded_square_frame() -> Mesh {
        let outline = [
            [-10.0, -10.0],
            [10.0, -10.0],
            [10.0, 10.0],
            [-10.0, 10.0],
            [-3.0, -3.0],
            [3.0, -3.0],
            [3.0, 3.0],
            [-3.0, 3.0],
        ];
        let vertices = [-10.0, 10.0]
            .into_iter()
            .flat_map(|z| outline.map(|[x, y]| [x, y, z]))
            .collect::<Vec<_>>();
        let mut faces = Vec::new();
        let mut quad = |a: u32, b: u32, c: u32, d: u32| {
            faces.push([a, b, c]);
            faces.push([a, c, d]);
        };
        for i in 0..4u32 {
            let j = (i + 1) % 4;
            quad(i, j, j + 8, i + 8);
            quad(4 + j, 4 + i, 4 + i + 8, 4 + j + 8);
            quad(8 + i, 8 + j, 12 + j, 12 + i);
            quad(j, i, 4 + i, 4 + j);
        }
        Mesh { vertices, faces }
    }

    #[test]
    // Numeric values are bounded by the validated geometry and sampling limits in this routine.
    #[allow(clippy::cast_possible_truncation)]
    fn process_defaults_and_trapped_cavity_detection() {
        assert_eq!(PrintProcess::Fdm.default_gap(), 0.5);
        assert_eq!(PrintProcess::Sla.default_gap(), 0.5);
        assert_eq!(PrintProcess::Sls.default_gap(), 0.6);
        let outer = cube([0.0; 3], [10.0; 3], false);
        let inner = cube([2.0; 3], [4.0; 3], true);
        let mut nested = outer.clone();
        let offset = nested.vertices.len() as u32;
        nested.vertices.extend(inner.vertices);
        nested
            .faces
            .extend(inner.faces.into_iter().map(|face| face.map(|i| i + offset)));
        let (solids, cavities) = print_bodies(&nested);
        assert_eq!(cavities.len(), 1);
        assert_eq!(solids[0].faces.len(), nested.faces.len());
    }

    #[test]
    // Numeric values are bounded by the validated geometry and sampling limits in this routine.
    #[allow(clippy::cast_possible_truncation)]
    fn restricted_drain_detects_unreachable_core_and_accepts_open_convex_volume() {
        let outer = cube([0.0; 3], [20.0; 3], false);
        let mut hollow = outer.clone();
        let inner = cube([5.0; 3], [15.0; 3], true);
        let offset = hollow.vertices.len() as u32;
        hollow.vertices.extend(inner.vertices);
        hollow
            .faces
            .extend(inner.faces.into_iter().map(|face| face.map(|i| i + offset)));

        let drain = super::restricted_drain(&hollow, 3.5, None);
        assert!(
            !drain.unresolved,
            "small fixture should fit the bounded grid"
        );
        assert!(drain.trapped.is_some(), "sealed cavity has no 3.5 mm route");
        let clear = super::restricted_drain(&outer, 3.5, None);
        assert!(!clear.unresolved);
        assert!(
            clear.trapped.is_none() && clear.undecided.is_none(),
            "solid convex positive control has no trapped core"
        );
        assert!(super::is_cardinal_extrusion(&extruded_square_frame()));
        assert!(!super::is_cardinal_extrusion(&hollow));
        // Convexity skips the drain grid, so an inside-out (negative volume) hollow must not pass as convex.
        let inverted = |mesh: &Mesh| Mesh {
            vertices: mesh.vertices.clone(),
            faces: mesh.faces.iter().map(|[a, b, c]| [*a, *c, *b]).collect(),
        };
        assert!(super::is_convex(&outer) && super::is_convex(&inverted(&outer)));
        assert!(!super::is_convex(&hollow) && !super::is_convex(&inverted(&hollow)));
    }

    #[test]
    fn restricted_drain_rejects_two_mm_vent_and_accepts_four_mm_control() {
        let fixture = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../tests/fixtures/printability_small_vent/"
        );
        let narrow = scad_mesh::load(format!("{fixture}vent_2mm.stl")).unwrap();
        let wide = scad_mesh::load(format!("{fixture}vent_4mm.stl")).unwrap();
        let drain = super::restricted_drain(&narrow, 3.5, None);
        assert!(
            !drain.unresolved,
            "2 mm vent fixture must fit the bounded grid"
        );
        assert!(
            drain.trapped.is_some(),
            "2 mm vent cannot drain a 3.5 mm route"
        );
        let drain = super::restricted_drain(&wide, 3.5, None);
        assert!(!drain.unresolved, "4 mm control must fit the bounded grid");
        assert!(
            drain.trapped.is_none() && drain.undecided.is_none(),
            "4 mm vent should drain the cavity"
        );
    }

    fn drain_fixture(name: &str) -> super::Drain {
        let path = format!(
            "{}/../../../tests/fixtures/printability_drain_resolution/{name}.stl",
            env!("CARGO_MANIFEST_DIR")
        );
        let drain = super::restricted_drain(&scad_mesh::load(path).unwrap(), 3.5, None);
        assert!(!drain.unresolved, "{name} must fit the voxel budget");
        drain
    }

    #[test]
    fn restricted_drain_never_passes_vents_under_three_and_a_half_mm() {
        // Old grid tolerance passed 2.8 and 3.4 mm vents (route margin sqrt(3)*pitch).
        let vent = drain_fixture("vent_2_8mm");
        assert!(
            vent.trapped.is_some(),
            "2.8 mm vent is definitely too small"
        );
        let vent = drain_fixture("vent_3_4mm");
        assert!(
            vent.trapped.is_some() || vent.undecided.is_some(),
            "3.4 mm vent must not pass"
        );
        let vent = drain_fixture("vent_5mm");
        assert!(
            vent.trapped.is_none() && vent.undecided.is_none(),
            "5 mm vent drains"
        );
    }

    #[test]
    fn restricted_drain_finds_thin_cavity_behind_pinhole_but_not_open_groove() {
        // Old code only looked for cores that fit a 3.5 mm ball, so thin cavities passed.
        assert!(drain_fixture("flat_3mm_pinhole").trapped.is_some());
        assert!(drain_fixture("plate_1_5mm_pinhole").trapped.is_some());
        let groove = drain_fixture("groove_3mm_open");
        assert!(
            groove.trapped.is_none() && groove.undecided.is_none(),
            "open groove drains"
        );
    }

    #[test]
    fn build_volume_uses_declared_bed_and_build_axis() {
        let part = cube([0.0; 3], [300.0, 40.0, 15.0], false);
        let default_extents = super::build_extents(&part, [0.0, 0.0, 1.0]);
        let turned_extents = super::build_extents(&part, [1.0, 0.0, 0.0]);
        assert_eq!(default_extents, [300.0, 40.0, 15.0]);
        assert_eq!(turned_extents, [40.0, 15.0, 300.0]);

        let mut lines = Vec::new();
        let mut failures = Vec::new();
        super::report_build_volume(default_extents, None, &mut lines, &mut failures);
        assert!(lines[1].starts_with("WARN: BUILD VOLUME"));
        assert!(failures.is_empty());

        let bed = Some([100.0, 50.0, 350.0]);
        super::report_build_volume(default_extents, bed, &mut lines, &mut failures);
        assert_eq!(failures.len(), 1);
        assert!(failures[0].contains("fit after a 90 deg turn (extents 40.0 x 15.0 x 300.0)"));

        failures.clear();
        super::report_build_volume(turned_extents, bed, &mut lines, &mut failures);
        assert!(failures.is_empty());
        assert!(lines.last().unwrap().ends_with("-- fits."));
    }

    #[test]
    fn separated_cubes_report_an_in_place_gap_and_thick_core() {
        let left = cube([0.0; 3], [2.0; 3], false);
        let right = cube([2.4, 0.0, 0.0], [4.4, 2.0, 2.0], false);
        let gaps = inplace_gaps(&[left.clone(), right], 1.0);
        assert_eq!(gaps.len(), 1);
        assert!((gaps[0].0 - 0.4).abs() < 1e-6);
        let (thick, _, _) = thickest_section(&left, 4.0).expect("closed cube has a thick section");
        assert!(thick > 1.5);
    }

    #[test]
    fn voxel_pass_is_identical_sequentially_and_in_parallel() {
        let mesh = cube([0.0; 3], [2.0; 3], false);
        let sequential = super::thickest_section_with_mode(&mesh, 4.0, false);
        let parallel = super::thickest_section_with_mode(&mesh, 4.0, true);
        assert_eq!(sequential, parallel);
    }
}
