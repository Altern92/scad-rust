use scad_core::model::{ResolveError, resolve_name};
use scad_core::record::{
    Bound, EvidenceClass, Geometry, Interval, Judged, Location, Measured, Record, Sense, Source,
    judge,
};
use scad_core::{ExitMap, Outcome, Verdict, num};
use scad_mesh::{
    Mesh, boolean,
    query::{QueryMesh, QueryPose, contact, distance},
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: Some(2),
    usage: 4,
    extra: &[("collisions-uncertain", 5)],
};
const NOISE_FLOOR: f64 = 0.5;

struct Part {
    path: PathBuf,
    mesh: std::rc::Rc<Mesh>,
    query: std::rc::Rc<QueryMesh>,
    prepared: Option<std::rc::Rc<boolean::PreparedSolid>>,
    watertight: bool,
    bounds: Option<[[f64; 3]; 2]>,
}

#[derive(Clone)]
struct Region {
    volume: f64,
    bounds: [[f64; 3]; 2],
}

struct FaceGroup {
    normal: [f64; 3],
    area: f64,
    faces: Vec<(usize, f64)>,
}

/// The longest inward ray of one face group: where it starts and the face it ends on.
struct Span {
    thickness: f64,
    ends: [[f64; 3]; 2],
}

/// The surface of a part at the pose the overlap was measured in.
pub(crate) type PosedPart<'a> = (&'a QueryMesh, &'a QueryPose);

fn usage(message: String) -> Outcome {
    Outcome::new(Verdict::Usage(message.clone()), Vec::new()).with_stderr(vec![message])
}

fn failed(lines: Vec<String>) -> Outcome {
    Outcome::new(Verdict::Fail, lines)
}

fn py_float(value: f64) -> String {
    let text = format!("{value}");
    if !text.contains('.') && !text.contains('e') && !text.contains('E') {
        format!("{text}.0")
    } else {
        text
    }
}

fn basename(path: &Path) -> String {
    path.file_name()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_owned()
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_owned()
}

/// Rewrite each contact name to the STL stem it resolves to (exact wins, else one
/// case-insensitive match); case-only duplicates are an error, unknown names stay as written.
fn resolve_contacts(contacts: &mut [Value], paths: &[PathBuf]) -> Result<(), String> {
    let stems: Vec<String> = paths.iter().map(|path| stem(path)).collect();
    for name in contacts
        .iter_mut()
        .filter_map(|entry| entry.get_mut("pair").and_then(Value::as_array_mut))
        .flatten()
    {
        match resolve_name(stems.iter().map(String::as_str), &value_string(name)) {
            Ok(found) => *name = Value::String(found.to_owned()),
            Err(ResolveError::Missing(_)) => {}
            Err(error) => return Err(format!("ERROR: contact {error}")),
        }
    }
    Ok(())
}

fn load_contacts(path: &Path) -> Result<Vec<Value>, String> {
    let source = fs::read_to_string(path).map_err(|error| {
        format!(
            "ERROR: cannot read contacts file {}: {error}",
            path.display()
        )
    })?;
    let mut data: Value = serde_json::from_str(&source).map_err(|error| {
        format!(
            "ERROR: cannot read contacts file {}: {error}",
            path.display()
        )
    })?;
    if let Some(object) = data.as_object_mut() {
        data = object
            .remove("contacts")
            .unwrap_or_else(|| Value::Array(Vec::new()));
    }
    let Some(entries) = data.as_array() else {
        return Err(format!(
            "ERROR: {} must contain a JSON list of contact entries, or an object with a \"contacts\" list.",
            path.display()
        ));
    };
    let contacts: Vec<_> = entries
        .iter()
        .filter(|entry| {
            entry
                .as_object()
                .is_some_and(|object| object.contains_key("pair"))
        })
        .cloned()
        .collect();
    for entry in &contacts {
        let pair = entry.get("pair").and_then(Value::as_array);
        if pair.is_none_or(|pair| pair.len() != 2) {
            return Err(format!(
                "ERROR: contact entry missing a 2-element 'pair': {entry}"
            ));
        }
        contact_numbers(entry).map_err(|e| format!("ERROR: contact {}: {e}", entry["pair"]))?;
        if entry.get("expected_interference_mm").is_some() {
            let derivation = entry.get("derivation").and_then(Value::as_str);
            if derivation.is_none_or(str::is_empty) {
                let pair = entry
                    .get("pair")
                    .and_then(Value::as_array)
                    .map(|pair| {
                        format!(
                            "['{}', '{}']",
                            pair.first().map(value_string).unwrap_or_default(),
                            pair.get(1).map(value_string).unwrap_or_default()
                        )
                    })
                    .unwrap_or_else(|| "[]".to_owned());
                return Err(format!(
                    "ERROR: contact {pair} declares expected_interference_mm but has no non-empty 'derivation' field. State which source parameters and formula this range came from (e.g. \"gear addendum overlap at module=1, see calculations.md section 3\") -- a hand-typed range with no traceable origin is exactly how a wrong declaration goes unnoticed (INCIDENTS.md, 2026-08-21)."
                ));
            }
        }
    }
    Ok(contacts)
}

fn match_contact<'a>(contacts: &'a [Value], a: &Path, b: &Path) -> Option<&'a Value> {
    let first = stem(a);
    let second = stem(b);
    contacts.iter().find(|entry| {
        let Some(pair) = entry.get("pair").and_then(Value::as_array) else {
            return false;
        };
        let left = pair.first().map(value_string).unwrap_or_default();
        let right = pair.get(1).map(value_string).unwrap_or_default();
        (left == first && right == second) || (left == second && right == first)
    })
}

fn value_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        _ => value.to_string(),
    }
}

/// A malformed range or box would silently default to 0 or be skipped, so reject it at load.
fn contact_numbers(entry: &Value) -> Result<(), String> {
    if let Some(v) = entry.get("expected_interference_mm") {
        for depth in num::finite_array::<2>(v, "expected_interference_mm")? {
            num::nonneg(depth, "expected_interference_mm")?;
        }
    }
    if let Some(v) = entry.get("expected_bounds") {
        value_bounds_checked(v, "expected_bounds")?;
    }
    if let Some(v) = entry.get("forbidden_regions") {
        let regions = v
            .as_array()
            .ok_or("forbidden_regions must be a list of boxes")?;
        for region in regions {
            value_bounds_checked(region, "forbidden_regions")?;
        }
    }
    Ok(())
}

fn range(decl: &Value) -> (f64, f64) {
    let values = decl
        .get("expected_interference_mm")
        .and_then(Value::as_array);
    let lo = values
        .and_then(|values| values.first())
        .and_then(|v| scad_core::num::finite(v, "expected_interference_mm").ok())
        .unwrap_or(0.0);
    let hi = values
        .and_then(|values| values.get(1))
        .and_then(|v| scad_core::num::finite(v, "expected_interference_mm").ok())
        .unwrap_or(0.0);
    (lo, hi)
}

fn joint(decl: &Value) -> String {
    decl.get("joint_type")
        .and_then(Value::as_str)
        .unwrap_or("declared")
        .to_owned()
}

fn suggested_stub(a: &Path, b: &Path) -> String {
    let value = json!({
        "pair": [
            a.file_stem().and_then(|value| value.to_str()).unwrap_or_default(),
            b.file_stem().and_then(|value| value.to_str()).unwrap_or_default(),
        ],
        "joint_type": "touching",
        "expected_interference_mm": [0.0, 0.0],
        "derivation": "AUTO-SUGGESTED by check_collisions.py -- REPLACE with the real reason this touch is intentional before trusting it.",
    });
    serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".to_owned())
}

pub(crate) const MAX_DECLARED_OVERLAP_FRACTION: f64 = 0.25;

pub(crate) fn overlap_volume(intersection: Option<&Mesh>) -> Option<f64> {
    let mesh = intersection?;
    if mesh.faces.is_empty() {
        return Some(0.0);
    }
    mesh.topology()
        .is_volume
        .then(|| mesh.metrics().volume)
        .filter(|volume| volume.is_finite())
}

fn collision_records(
    parts: &[Part],
    contacts: &[Value],
    failures: &[String],
    min_clearance: f64,
    touch_tolerance: f64,
    near_miss_tolerance: f64,
    requirement: Option<&Path>,
) -> (Vec<Value>, bool) {
    let mut records = Vec::new();
    let mut uncertain = false;
    let reach = min_clearance.max(touch_tolerance).max(near_miss_tolerance) + 1e-6;
    for left in 0..parts.len() {
        for right in left + 1..parts.len() {
            let (a, b) = (&parts[left], &parts[right]);
            let label = make_label(&a.path, &b.path);
            let pair_failed = failures
                .iter()
                .any(|failure| failure_names_pair(failure, &label));
            if match_contact(contacts, &a.path, &b.path).is_none()
                && bounds_gap(a, b).is_some_and(|gap| gap > reach)
            {
                continue;
            }
            let declaration = match_contact(contacts, &a.path, &b.path);
            // The collision check treats non-volume meshes as unreliable. Do not turn a
            // zero/ambiguous query result from those meshes into a measured interval that can
            // promote the legacy degraded check to exit 5.
            let query_is_reliable =
                a.watertight && b.watertight && a.prepared.is_some() && b.prepared.is_some();
            let contact = query_is_reliable
                .then(|| {
                    contact(
                        &a.query,
                        &QueryPose::IDENTITY,
                        &b.query,
                        &QueryPose::IDENTITY,
                        reach,
                    )
                })
                .transpose()
                .ok()
                .flatten()
                .flatten();
            let signed = contact.map(|hit| {
                let distance = hit.signed_distance;
                if distance.abs() <= 1e-8 {
                    0.0
                } else {
                    distance
                }
            });
            let exact_intersection = (query_is_reliable && bounds_gap(a, b) == Some(0.0))
                .then(|| match (&a.prepared, &b.prepared) {
                    (Some(a), Some(b)) => boolean::intersection_prepared(a, b),
                    _ => boolean::intersection(&a.mesh, &b.mesh),
                })
                .transpose()
                .ok()
                .flatten();
            let boolean_overlap = exact_intersection
                .as_ref()
                .is_some_and(|intersection| !intersection.faces.is_empty());
            let exact_mesh_measurement = boolean_overlap
                || (exact_intersection.is_some()
                    && signed.is_some_and(|distance| distance <= 1e-8));
            let exact_contact_depth = exact_mesh_measurement
                .then_some(exact_intersection.as_ref())
                .flatten()
                .and_then(|intersection| {
                    bounded_depth(
                        signed.map(|distance| (-distance).max(0.0)),
                        Some(intersection),
                        &a.mesh,
                        &b.mesh,
                    )
                    .map(|depth| depth.max(buried(a, b, Some(intersection))))
                });
            let (value, limit, sense, unit, source) = if let Some(decl) = declaration {
                let (lo, _) = range(decl);
                let depth =
                    exact_contact_depth.or_else(|| signed.map(|distance| (-distance).max(0.0)));
                (depth, lo, Sense::AtLeast, "mm", requirement)
            } else {
                let gap = query_is_reliable
                    .then(|| {
                        signed.filter(|distance| *distance < 0.0).or_else(|| {
                            distance(
                                &a.query,
                                &QueryPose::IDENTITY,
                                &b.query,
                                &QueryPose::IDENTITY,
                            )
                            .ok()
                        })
                    })
                    .flatten();
                (gap, min_clearance, Sense::AtLeast, "mm", None)
            };
            // Contact and distance queries operate directly on the input triangle meshes;
            // their reported values are exact for those meshes. STL-vs-design chord error
            // does not apply to mesh-vs-mesh collision measurements.
            let resolution = 0.0;
            let mut r = Record::new(
                format!("collision:{}:{}", stem(&a.path), stem(&b.path)),
                "collisions",
                env!("CARGO_PKG_VERSION"),
                Judged::Inconclusive,
                EvidenceClass::Bounded,
            );
            r.formulas = vec![scad_core::formula::COL_007, scad_core::formula::COL_001];
            r.derived_from.geometry = [a, b]
                .iter()
                .map(|part| Geometry {
                    path: part.path.display().to_string(),
                    sha256: crate::validate::hash(&part.path),
                    repaired: false,
                })
                .collect();
            r.derived_from.solver = Some("scad-mesh contact and distance queries".into());
            r.derived_from.requirement_source = source.map(|path| Source {
                name: path.display().to_string(),
                sha256: crate::validate::hash(path),
            });
            r.assumptions = vec!["rigid bodies".into(), "nominal mesh geometry".into()];
            if let Some(value) = value {
                let interval = Interval {
                    lo: value - resolution,
                    hi: value + resolution,
                    bound: Bound::Proven,
                    basis: "proven bound: exact triangle-mesh contact and distance queries".into(),
                };
                let mut verdict = judge(&interval, limit, sense);
                let mut limit_uncertain = verdict == Judged::Inconclusive;
                if pair_failed {
                    verdict = Judged::Fail;
                }
                let missing_hash = r
                    .derived_from
                    .geometry
                    .iter()
                    .any(|g| g.sha256.as_deref().is_none_or(str::is_empty));
                if missing_hash && verdict == Judged::Pass {
                    verdict = Judged::Inconclusive;
                }
                if !pair_failed && let Some(decl) = declaration {
                    let upper = range(decl).1;
                    if interval.lo > upper {
                        verdict = Judged::Fail;
                    } else if interval.hi > upper && interval.lo <= upper {
                        verdict = Judged::Inconclusive;
                        limit_uncertain = true;
                    }
                }
                uncertain |= limit_uncertain;
                r.verdict = verdict;
                if verdict == Judged::Fail
                    && let Some(bounds) = exact_intersection
                        .as_ref()
                        .and_then(|mesh| mesh.metrics().bounds)
                {
                    r.location = Some(Location {
                        part: Some(stem(&a.path)),
                        geometry: a.path.display().to_string(),
                        bbox_mm: bounds,
                    });
                }
                r.measured = Some(Measured {
                    value,
                    unit: unit.into(),
                    uncertainty: Some(interval),
                    limit,
                    sense,
                });
                r.resolve = json!({
                    "limit_source": if declaration.is_some() {
                        requirement.map_or_else(|| "joints.json contact expected_interference_mm".to_owned(), |path| path.display().to_string())
                    } else {
                        "--min-clearance option".to_owned()
                    },
                    "declared_interference_range_mm": declaration.map(range),
                    "mesh_resolution_mm": resolution,
                    "on_inconclusive": "render finer with higher $fn or reduce the mesh pitch/step, then recheck",
                });
            } else {
                // Preserve the checker's legacy degraded result when the mesh query could not
                // produce a measurement. The record is inconclusive, but no interval crossed a
                // limit because there is no measured value to compare.
            }
            if r.derived_from
                .geometry
                .iter()
                .any(|g| g.sha256.as_deref().is_none_or(str::is_empty))
                && r.verdict != Judged::Fail
            {
                r.verdict = Judged::Inconclusive;
            }
            let _ = scad_core::record::push(&r, &mut records);
            if r.verdict == Judged::Pass
                && records
                    .last()
                    .is_some_and(|record| record["verdict"] == "INCONCLUSIVE")
            {
                uncertain = true;
            }
        }
    }
    (records, uncertain)
}

fn piece_depth(mesh: &Mesh) -> Option<f64> {
    let best = least_extent(mesh)?;
    let spans = piece_spans(mesh, 0.1)?;
    let best = spans.iter().map(|span| span.thickness).fold(best, f64::min);
    best.is_finite().then_some(best)
}

fn least_extent(mesh: &Mesh) -> Option<f64> {
    let extents = extents(mesh.metrics().bounds?);
    Some(extents.into_iter().fold(f64::INFINITY, f64::min))
}

/// One span per group of same-facing faces that has at least `min_share` of the largest group's area.
fn piece_spans(mesh: &Mesh, min_share: f64) -> Option<Vec<Span>> {
    let bounds = mesh.metrics().bounds?;
    let mut spans = Vec::new();
    let query = QueryMesh::new(mesh).ok()?;
    let mut groups: Vec<FaceGroup> = Vec::new();
    for (index, face) in mesh.faces.iter().enumerate() {
        let [a, b, c] = face.map(|vertex| mesh.vertices[vertex as usize]);
        let ab = std::array::from_fn::<_, 3, _>(|axis| b[axis] - a[axis]);
        let ac = std::array::from_fn::<_, 3, _>(|axis| c[axis] - a[axis]);
        let cross = [
            ab[1] * ac[2] - ab[2] * ac[1],
            ab[2] * ac[0] - ab[0] * ac[2],
            ab[0] * ac[1] - ab[1] * ac[0],
        ];
        let area = cross.iter().map(|value| value * value).sum::<f64>().sqrt() * 0.5;
        if area <= 1e-12 {
            continue;
        }
        let normal = cross.map(|value| value / (2.0 * area));
        if let Some(group) = groups
            .iter_mut()
            .find(|group| dot(group.normal, normal) > 0.99)
        {
            group.area += area;
            group.faces.push((index, area));
        } else {
            groups.push(FaceGroup {
                normal,
                area,
                faces: vec![(index, area)],
            });
        }
    }
    let largest = groups.iter().map(|group| group.area).fold(0.0, f64::max);
    let identity = QueryPose::IDENTITY;
    for FaceGroup {
        normal,
        area,
        mut faces,
    } in groups
    {
        if area < min_share * largest {
            continue;
        }
        faces.sort_by(|left, right| right.1.total_cmp(&left.1));
        faces.truncate(64);
        let mut longest: Option<Span> = None;
        for (index, _) in faces {
            let face = mesh.faces[index];
            let [a, b, c] = face.map(|vertex| mesh.vertices[vertex as usize]);
            let origin = std::array::from_fn(|axis| {
                (a[axis] + b[axis] + c[axis]) / 3.0 - 1e-5 * normal[axis]
            });
            if let Ok(Some(hit)) = query.cast_ray(
                &identity,
                origin,
                normal.map(|value| -value),
                2.0 * extents(bounds)
                    .into_iter()
                    .map(|v| v * v)
                    .sum::<f64>()
                    .sqrt(),
            ) && hit.distance > 1e-4
                && longest
                    .as_ref()
                    .is_none_or(|span| hit.distance > span.thickness)
            {
                longest = Some(Span {
                    thickness: hit.distance,
                    ends: [origin, hit.point],
                });
            }
        }
        spans.extend(longest);
    }
    Some(spans)
}

/// A second look at pieces whose thin direction runs between two faces of the same part: that is
/// the part's own thickness (a fin buried in a block), not a penetration. Returns the least span
/// that does separate the parts there; `None` when no piece is like that.
pub(crate) fn buried_depth(inter: Option<&Mesh>, parts: [PosedPart; 2]) -> Option<f64> {
    inter?
        .split()
        .iter()
        .filter(|piece| {
            // the same slivers `bounded_depth_geometry` leaves out
            let metrics = piece.metrics();
            let volume = metrics.volume.abs();
            volume > 1e-6 && 2.0 * volume / metrics.area.max(1e-9) >= 0.01
        })
        .filter_map(|piece| {
            let thin = piece_spans(piece, 0.1)?
                .into_iter()
                .min_by(|left, right| left.thickness.total_cmp(&right.thickness))
                .filter(|span| least_extent(piece).is_some_and(|least| span.thickness <= least))?;
            let owner = same_part(&thin, parts)?;
            // The tip of a long fin is a small face, so every group counts here. Spans between the
            // two parts come first; a fin that goes right through has only the other part's own.
            piece_spans(piece, 0.0)?
                .into_iter()
                .map(|span| (same_part(&span, parts), span.thickness))
                .filter(|(part, _)| *part != Some(owner))
                .min_by(|left, right| {
                    (left.0.is_some().cmp(&right.0.is_some())).then(left.1.total_cmp(&right.1))
                })
                .map(|(_, thickness)| thickness)
        })
        .reduce(f64::max)
}

fn buried(a: &Part, b: &Part, inter: Option<&Mesh>) -> f64 {
    let identity = QueryPose::IDENTITY;
    buried_depth(inter, [(&a.query, &identity), (&b.query, &identity)]).unwrap_or(0.0)
}

/// The part that alone owns both ends of the span. `None` when the ends can belong to different
/// parts, which includes a face that lies on both surfaces.
fn same_part(span: &Span, parts: [PosedPart; 2]) -> Option<usize> {
    // Ray origins sit 1e-5 mm inside the face; STL coordinates are single precision.
    const ON_SURFACE_MM: f64 = 1e-4;
    let [from, to] = span.ends.map(|point| {
        parts.map(|(query, pose)| {
            matches!(
                query.closest_point(pose, point, false, Some(ON_SURFACE_MM)),
                Ok(Some(_))
            )
        })
    });
    (0..2).find(|&part| from[part] && to[part] && !from[1 - part] && !to[1 - part])
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|axis| a[axis] * b[axis]).sum()
}

fn intersection_regions(inter: Option<&Mesh>) -> Option<Vec<Region>> {
    let mesh = inter?;
    if mesh.faces.is_empty() {
        return Some(Vec::new());
    }
    let mut regions = Vec::new();
    for piece in mesh.split() {
        let measurements = piece.metrics();
        let volume = measurements.volume;
        if !piece.topology().is_volume && volume.abs() >= 1.0 {
            continue;
        }
        if volume.abs() < NOISE_FLOOR {
            continue;
        }
        let Some(bounds) = measurements.bounds else {
            continue;
        };
        regions.push(Region { volume, bounds });
    }
    Some(regions)
}

pub(crate) fn bounded_depth(
    depth: Option<f64>,
    inter: Option<&Mesh>,
    mesh_a: &Mesh,
    mesh_b: &Mesh,
) -> Option<f64> {
    bounded_depth_geometry(
        depth,
        inter,
        mesh_a.metrics().volume.abs(),
        mesh_a.metrics().bounds,
        mesh_b.metrics().volume.abs(),
        mesh_b.metrics().bounds,
    )
}

pub(crate) fn bounded_depth_geometry(
    depth: Option<f64>,
    inter: Option<&Mesh>,
    volume_a: f64,
    bounds_a: Option<[[f64; 3]; 2]>,
    volume_b: f64,
    bounds_b: Option<[[f64; 3]; 2]>,
) -> Option<f64> {
    let Some(inter) = inter else {
        return depth;
    };
    if inter.faces.is_empty() {
        return Some(0.0);
    }
    let pieces = inter.split();
    let mut measured = Vec::new();
    let mut mean_thickness = 0.0_f64;
    for piece in pieces {
        let metrics = piece.metrics();
        let thickness = 2.0 * metrics.volume.abs() / metrics.area.max(1e-9);
        if metrics.volume.abs() <= 1e-6 || thickness < 0.01 {
            continue;
        }
        mean_thickness = mean_thickness.max(thickness);
        if let Some(depth) = piece_depth(&piece) {
            measured.push(depth);
        } else if let Some(extents) = metrics.bounds.map(extents) {
            measured.push(extents.into_iter().fold(f64::INFINITY, f64::min));
        }
    }
    let geometric = measured.into_iter().fold(0.0, f64::max);
    let capped = depth
        .filter(|depth| *depth > 1e-8)
        .unwrap_or(geometric)
        .min(geometric.max(depth.unwrap_or(0.0)))
        // The contact depth is per triangle pair: off-axis it reads ~0 on a deep overlap. The
        // overlap piece's mean thickness 2V/A is frame-independent and never above its width.
        .max(mean_thickness);
    let intersection_volume = inter.metrics().volume.abs();
    let (small, big, small_volume) = if volume_a <= volume_b {
        (bounds_a, bounds_b, volume_a)
    } else {
        (bounds_b, bounds_a, volume_b)
    };
    if intersection_volume >= 0.99 * small_volume
        && small_volume > 0.0
        && let (Some([small_min, small_max]), Some([big_min, big_max])) = (small, big)
    {
        let exit = (0..3)
            .map(|axis| (big_max[axis] - small_min[axis]).min(small_max[axis] - big_min[axis]))
            .fold(f64::INFINITY, f64::min);
        return Some(capped.max(exit));
    }
    Some(capped)
}

fn extents(bounds: [[f64; 3]; 2]) -> [f64; 3] {
    std::array::from_fn(|axis| bounds[1][axis] - bounds[0][axis])
}

fn bounds_gap(a: &Part, b: &Part) -> Option<f64> {
    let (a, b) = (a.bounds?, b.bounds?);
    Some(aabb_gap(a, b))
}

fn aabb_gap(a: [[f64; 3]; 2], b: [[f64; 3]; 2]) -> f64 {
    let [x, y, z] = std::array::from_fn(|axis| {
        (b[0][axis] - a[1][axis])
            .max(a[0][axis] - b[1][axis])
            .max(0.0)
    });
    x.hypot(y).hypot(z)
}

fn region_list(regions: &[Region]) -> String {
    regions
        .iter()
        .map(|region| {
            let [[x0, y0, z0], [x1, y1, z1]] = region.bounds;
            format!(
                "{:.1}mm^3 at [[{}, {}, {}], [{}, {}, {}]]",
                region.volume,
                py_float((x0 * 10.0).round() / 10.0),
                py_float((y0 * 10.0).round() / 10.0),
                py_float((z0 * 10.0).round() / 10.0),
                py_float((x1 * 10.0).round() / 10.0),
                py_float((y1 * 10.0).round() / 10.0),
                py_float((z1 * 10.0).round() / 10.0),
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn bbox_inside(region: &Region, expected: [[f64; 3]; 2], margin: f64) -> bool {
    (0..3).all(|axis| {
        region.bounds[0][axis] >= expected[0][axis] - margin
            && region.bounds[1][axis] <= expected[1][axis] + margin
    })
}

fn intersects(left: [[f64; 3]; 2], right: [[f64; 3]; 2]) -> bool {
    (0..3).all(|axis| left[0][axis] <= right[1][axis] && left[1][axis] >= right[0][axis])
}

fn value_bounds(value: &Value) -> Option<[[f64; 3]; 2]> {
    value_bounds_checked(value, "box").ok()
}

fn value_bounds_checked(value: &Value, field: &str) -> Result<[[f64; 3]; 2], String> {
    let rows = value
        .as_array()
        .filter(|rows| rows.len() == 2)
        .ok_or_else(|| format!("{field} must be [[x, y, z], [x, y, z]] (got {value})"))?;
    Ok([
        num::finite_array::<3>(&rows[0], field)?,
        num::finite_array::<3>(&rows[1], field)?,
    ])
}

fn make_label(a: &Path, b: &Path) -> String {
    format!("{} <-> {}", basename(a), basename(b))
}

/// True when `failure` ("KIND: <label>, ..." or "KIND: <label> is ...") is about exactly this pair.
/// A substring test would let `arm.stl <-> base.stl` match `forearm.stl <-> base.stl`.
fn failure_names_pair(failure: &str, label: &str) -> bool {
    failure
        .split_once(": ")
        .and_then(|(_, rest)| rest.strip_prefix(label))
        .is_some_and(|after| after.is_empty() || after.starts_with([',', ' ']))
}

fn evaluate_pairs(
    parts: &[Part],
    contacts: &[Value],
    min_clearance: f64,
    touch_tolerance: f64,
    near_miss_tolerance: f64,
) -> (Vec<String>, Vec<String>, bool, usize) {
    let mut failures = Vec::new();
    let mut notes = Vec::new();
    let mut degraded = false;
    let mut exact_pairs = 0;
    let mut far_pairs = 0;
    let mut judged_pairs = 0usize;
    let reach = min_clearance.max(touch_tolerance).max(near_miss_tolerance) + 1e-6;
    for left in 0..parts.len() {
        for right in (left + 1)..parts.len() {
            let a = &parts[left];
            let b = &parts[right];
            let declaration = match_contact(contacts, &a.path, &b.path);
            let gap = bounds_gap(a, b);
            // The broad-phase comparison is itself a judgement: a close pair proceeds to
            // the narrow phase, while a distant pair is cleared here.
            judged_pairs = judged_pairs.saturating_add(1);
            if declaration.is_none() && gap.is_some_and(|gap| gap > reach) {
                far_pairs += 1;
                continue;
            }
            let label = make_label(&a.path, &b.path);
            let identity = QueryPose::IDENTITY;
            let hit = contact(&a.query, &identity, &b.query, &identity, 0.0);
            let inter = (gap == Some(0.0))
                .then(|| match (&a.prepared, &b.prepared) {
                    (Some(a), Some(b)) => boolean::intersection_prepared(a, b),
                    _ => boolean::intersection(&a.mesh, &b.mesh),
                })
                .transpose();
            let mut unverified = false;
            if let Err(error) = &hit {
                notes.push(format!("UNVERIFIED contact: {label} ({error})"));
                unverified = true;
            }
            if let Err(error) = &inter {
                notes.push(format!("UNVERIFIED overlap: {label} ({error})"));
                unverified = true;
            }
            degraded |= unverified;
            let hit = hit.ok().flatten();
            let inter = inter.ok().flatten();
            let volume = overlap_volume(inter.as_ref());
            let hit_depth = hit.map(|hit| -hit.signed_distance);
            let depth = (hit_depth.is_some() || inter.is_some())
                .then(|| bounded_depth(hit_depth, inter.as_ref(), &a.mesh, &b.mesh))
                .flatten()
                .map(|depth| depth.max(buried(a, b, inter.as_ref())));
            // Parry reports exact face contact as a zero-depth contact. The pinned
            // FCL oracle distinguishes that from overlap; a positive-volume
            // manifold result supplies the missing distinction when available.
            let overlaps = depth.is_some_and(|depth| depth > 1e-8)
                || volume.is_some_and(|volume| volume > 1e-6);
            if overlaps {
                if declaration.is_none() {
                    let extra = depth
                        .map(|depth| format!(", penetration depth {depth:.3} mm"))
                        .unwrap_or_else(|| {
                            volume
                                .filter(|volume| *volume != 0.0)
                                .map(|volume| format!(", overlap volume {volume:.2} mm^3"))
                                .unwrap_or_default()
                        });
                    if depth.is_some_and(|depth| depth <= touch_tolerance) {
                        failures.push(format!(
                            "CANDIDATE INTENTIONAL TOUCH: {label}{extra} -- shallow enough (<= {touch_tolerance} mm) to plausibly be an intentional design touch (e.g. a split line) that was never declared. NOT auto-authorized -- Hint: confirm it's actually intentional, then add this to joints.json's \"contacts\":\n{}",
                            suggested_stub(&a.path, &b.path)
                        ));
                    } else {
                        failures.push(format!("UNINTENDED INTERFERENCE: {label}{extra}, allowed 0 mm (no contact declared for this pair) -- Hint: move or resize one of the two, or declare the pair in joints.json with an interference window"));
                    }
                    continue;
                }
                let declaration = declaration.unwrap_or(&Value::Null);
                let (lo, hi) = range(declaration);
                let joint_type = joint(declaration);
                if let Some(depth) = depth {
                    if depth < lo || depth > hi {
                        failures.push(format!(
                            "DECLARED INTERFERENCE OUT OF RANGE: {label} is declared '{joint_type}' ({lo}-{hi} mm), but measured penetration depth is {depth:.3} mm -- Hint: change the fit size/position so the depth lands in the declared range, or correct expected_interference_mm in joints.json"
                        ));
                        continue;
                    }
                    if unverified {
                        continue;
                    }
                    let regions = intersection_regions(inter.as_ref());
                    let multi_region_ok = declaration
                        .get("multi_region_ok")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let forbidden = declaration
                        .get("forbidden_regions")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    if let Some(regions) = regions.as_ref() {
                        let mut hits = Vec::new();
                        for region in regions {
                            for forbidden in &forbidden {
                                let Some(bounds) = value_bounds(forbidden) else {
                                    continue;
                                };
                                if intersects(region.bounds, bounds) {
                                    hits.push((region, forbidden));
                                    break;
                                }
                            }
                        }
                        if !hits.is_empty() {
                            let hit_list = hits
                                .iter()
                                .map(|(region, forbidden)| {
                                    format!(
                                        "{} overlaps forbidden {}",
                                        region_list(std::slice::from_ref(region)),
                                        forbidden
                                    )
                                })
                                .collect::<Vec<_>>()
                                .join("; ");
                            failures.push(format!(
                                "CONTACT IN FORBIDDEN REGION: {label} is declared '{joint_type}', but touches inside a declared forbidden_regions box: {hit_list}. This zone was explicitly named as NOT part of this joint -- Hint: fix the position/size at the source, or correct forbidden_regions in joints.json."
                            ));
                            continue;
                        }
                        if let Some(expected) =
                            declaration.get("expected_bounds").and_then(value_bounds)
                        {
                            let unauthorized: Vec<_> = regions
                                .iter()
                                .filter(|region| !bbox_inside(region, expected, 0.5))
                                .collect();
                            if !unauthorized.is_empty() {
                                failures.push(format!(
                                    "UNAUTHORIZED CONTACT REGION: {label} is declared '{joint_type}' with expected_bounds {}, but {} region(s) fall outside it: {}. A declaration authorizes contact only where its own derivation says it should occur -- this looks like a real, unrelated collision, not the declared joint. Hint: move or resize the part that overlaps outside expected_bounds, or correct expected_bounds in joints.json.",
                                    declaration.get("expected_bounds").map(Value::to_string).unwrap_or_default(),
                                    unauthorized.len(),
                                    region_list(&unauthorized.into_iter().cloned().collect::<Vec<_>>()),
                                ));
                                continue;
                            }
                        }
                        if regions.len() > 1 && !multi_region_ok {
                            failures.push(format!(
                                "MULTIPLE DISJOINT CONTACT REGIONS: {label} is declared '{joint_type}' as a single contact, but the overlap splits into {} spatially separate regions: {}. A single-purpose joint touches in one contiguous region -- this looks like a legitimate contact PLUS an unrelated structural collision hiding behind the same declared range. Hint: separate the extra overlap at the source. If this joint genuinely touches in several places on purpose, declare \"multi_region_ok\": true on this contact entry.",
                                regions.len(), region_list(regions)
                            ));
                            continue;
                        }
                    }
                    // A depth inside the declared window does not rule out swallowing a thin part whole.
                    if let Some(volume) = volume
                        && hi > 0.0
                        && a.watertight
                        && b.watertight
                    {
                        let min_own_volume = a
                            .mesh
                            .metrics()
                            .volume
                            .abs()
                            .min(b.mesh.metrics().volume.abs());
                        if min_own_volume > 0.0
                            && volume > MAX_DECLARED_OVERLAP_FRACTION * min_own_volume
                        {
                            failures.push(format!(
                                "IMPLAUSIBLE DECLARED OVERLAP: {label} is declared '{joint_type}' ({}-{} mm, measured depth {depth:.3} mm), but the {volume:.2} mm^3 overlap is {:.0}% of the smaller part's own volume -- far beyond what a surface-level interference fit produces. This is gross overlap, not a press fit; Hint: fix the position/size at the source.",
                                py_float(lo), py_float(hi), 100.0 * volume / min_own_volume
                            ));
                            continue;
                        }
                    }
                    let volume_text = volume
                        .map(|volume| format!(", overlap volume {volume:.2} mm^3"))
                        .unwrap_or_default();
                    let region_text = regions
                        .as_ref()
                        .map(|regions| format!(", {} contact region(s)", regions.len()))
                        .unwrap_or_default();
                    notes.push(format!(
                        "OK (intentional {joint_type}): {label}, penetration depth {depth:.3} mm, declared range {}-{} mm{volume_text}{region_text}",
                        py_float(lo), py_float(hi)
                    ));
                    continue;
                }
                if volume.is_none() {
                    notes.push(format!(
                        "UNVERIFIED {joint_type}: {label} overlaps as declared, but neither penetration depth nor a mesh boolean engine is available to measure it against the {}-{} mm range (build with the Rust Manifold backend enabled)",
                        py_float(lo), py_float(hi)
                    ));
                    degraded = true;
                } else if hi <= 0.0 && volume.is_some_and(|volume| volume > 0.0) {
                    failures.push(format!(
                        "DECLARED CONTACT EXCEEDED: {label} is declared '{joint_type}' with no permitted interference, but overlaps by {:.2} mm^3 -- Hint: remove the overlap at the source, or give the contact an expected_interference_mm window in joints.json",
                        volume.unwrap_or_default()
                    ));
                } else {
                    let min_own_volume = if hi > 0.0 && a.watertight && b.watertight {
                        Some(
                            a.mesh
                                .metrics()
                                .volume
                                .abs()
                                .min(b.mesh.metrics().volume.abs()),
                        )
                    } else {
                        None
                    };
                    if let (Some(volume), Some(min_own_volume)) = (volume, min_own_volume)
                        && min_own_volume > 0.0
                        && volume > MAX_DECLARED_OVERLAP_FRACTION * min_own_volume
                    {
                        failures.push(format!(
                            "IMPLAUSIBLE DECLARED OVERLAP: {label} is declared '{joint_type}' ({}-{} mm), but the {volume:.2} mm^3 overlap is {:.0}% of the smaller part's own volume -- far beyond what a surface-level interference fit produces. This is gross overlap, not a press fit; Hint: fix the position/size at the source.",
                            py_float(lo), py_float(hi), 100.0 * volume / min_own_volume
                        ));
                    } else if let Some(volume) = volume {
                        notes.push(format!(
                            "OK (intentional {joint_type}, volume-only fallback): {label}, overlap {volume:.2} mm^3, declared range {}-{} mm",
                            py_float(lo), py_float(hi)
                        ));
                    }
                }
                continue;
            }
            if let Some(declaration) = declaration {
                let (lo, _) = range(declaration);
                if lo > 0.0 && !unverified {
                    failures.push(format!(
                        "MISSING INTERFERENCE: {label} is declared '{}' needing at least {} mm interference, but the parts do not touch -- Hint: move the parts so they overlap by the declared amount, or lower expected_interference_mm in joints.json",
                        declaration.get("joint_type").and_then(Value::as_str).unwrap_or("press_fit"),
                        py_float(lo)
                    ));
                }
                continue;
            }
            exact_pairs += 1;
            match distance(&a.query, &identity, &b.query, &identity) {
                Ok(distance) if distance <= touch_tolerance => {
                    let distance = if distance == 0.0 && hit.is_some() { -0.0 } else { distance };
                    let measured = if distance == 0.0 && hit.is_some() {
                        format!(
                            "penetration depth {:.3} mm (gap {distance:.3} mm)",
                            distance.max(0.0)
                        )
                    } else {
                        format!("gap {distance:.3} mm")
                    };
                    failures.push(format!(
                        "CANDIDATE INTENTIONAL TOUCH: {label}, {measured} -- close enough (<= {touch_tolerance} mm) to plausibly be an intentional design touch that was never declared. NOT auto-authorized -- Hint: confirm it's actually intentional, then add this to joints.json's \"contacts\":\n{}",
                        suggested_stub(&a.path, &b.path)
                    ));
                }
                Ok(distance) if min_clearance > 0.0 && distance < min_clearance => failures.push(format!(
                    "INSUFFICIENT CLEARANCE: {label} gap {distance:.3} mm < required {min_clearance:.3} mm -- Hint: open the gap at the source (move or resize one part), do not lower --min-clearance"
                )),
                Ok(distance) if distance <= near_miss_tolerance => notes.push(format!(
                    "NEAR MISS: {label} gap {distance:.3} mm (<= {near_miss_tolerance} mm) -- not failed, but this band is more often a real design sensitivity than a benign touch, so it's flagged rather than auto-suggested as intentional. Worth a second look."
                )),
                Ok(_) => {}
                Err(_) => {
                    notes.push(format!("UNVERIFIED clearance: {label} (distance query failed)"));
                    degraded = true;
                }
            }
        }
    }
    notes.push(format!(
        "pairs: {exact_pairs} of {} clear pairs distance-tested exactly (the rest have bounding boxes more than {reach:.3} mm apart)",
        exact_pairs + far_pairs
    ));
    (failures, notes, degraded, judged_pairs)
}

#[allow(clippy::too_many_arguments)]
pub fn run(
    paths: &[PathBuf],
    min_clearance: f64,
    expected_contacts: Option<&Path>,
    strict: bool,
    touch_tolerance: f64,
    near_miss_tolerance: f64,
) -> Outcome {
    run_with_assets(
        paths,
        min_clearance,
        expected_contacts,
        strict,
        touch_tolerance,
        near_miss_tolerance,
        None,
    )
}

pub(crate) fn run_with_assets(
    paths: &[PathBuf],
    min_clearance: f64,
    expected_contacts: Option<&Path>,
    strict: bool,
    touch_tolerance: f64,
    near_miss_tolerance: f64,
    mut assets: Option<&mut crate::mesh_assets::MeshAssets>,
) -> Outcome {
    if paths.len() < 2 {
        let message = "Need at least 2 STL files to check for collisions.".to_owned();
        return Outcome::new(Verdict::Usage(message.clone()), Vec::new())
            .with_stderr(vec![message]);
    }
    // NaN makes `distance < min_clearance` false and silently skips the clearance check.
    if [min_clearance, touch_tolerance, near_miss_tolerance]
        .iter()
        .any(|v| num::nonneg(*v, "").is_err())
    {
        return usage(
            "error: --min-clearance, --touch-tolerance and --near-miss-tolerance must be finite and nonnegative"
                .into(),
        );
    }
    let mut contacts = match expected_contacts {
        Some(path) => match load_contacts(path) {
            Ok(contacts) => contacts,
            Err(message) => return usage(message),
        },
        None => Vec::new(),
    };
    if let Err(message) = resolve_contacts(&mut contacts, paths) {
        return usage(message);
    }
    let mut parts = Vec::new();
    let mut prefix = Vec::new();
    let mut degraded = false;
    for path in paths {
        let mesh = match if let Some(assets) = assets.as_deref_mut() {
            assets.load(path)
        } else {
            scad_mesh::load(path).map(std::rc::Rc::new)
        } {
            Ok(mesh) => mesh,
            Err(error) => return usage(format!("ERROR: cannot load {}: {error}", path.display())),
        };
        if mesh.faces.is_empty() {
            return usage(format!("ERROR: {} contains no geometry.", path.display()));
        }
        let watertight = mesh.topology().is_watertight;
        if !watertight {
            let level = if strict { "ERROR" } else { "DEGRADED" };
            prefix.push(format!(
                "{level}: {} is not watertight -- collision results for it are unreliable.",
                path.display()
            ));
            if strict {
                return failed(prefix);
            }
            degraded = true;
        }
        let query = match if let Some(assets) = assets.as_deref() {
            assets.query(path, &mesh)
        } else {
            QueryMesh::new(&mesh).map(std::rc::Rc::new)
        } {
            Ok(query) => query,
            Err(error) => {
                return usage(format!(
                    "ERROR: cannot load mesh {}: {error}",
                    path.display()
                ));
            }
        };
        let prepared = match assets.as_deref() {
            Some(assets) => assets.prepared(path, &mesh).ok(),
            None => boolean::PreparedSolid::new(&mesh)
                .ok()
                .map(std::rc::Rc::new),
        };
        let bounds = mesh.metrics().bounds;
        parts.push(Part {
            path: path.clone(),
            mesh,
            query,
            prepared,
            watertight,
            bounds,
        });
    }
    let (failures, notes, pair_degraded, judged_pairs) = evaluate_pairs(
        &parts,
        &contacts,
        min_clearance,
        touch_tolerance,
        near_miss_tolerance,
    );
    let (records, records_uncertain) = collision_records(
        &parts,
        &contacts,
        &failures,
        min_clearance,
        touch_tolerance,
        near_miss_tolerance,
        expected_contacts,
    );
    let with_records = |mut outcome: Outcome| {
        outcome.json = Some(json!({"records": records}));
        outcome
    };
    let mut lines = prefix;
    lines.extend(notes.into_iter().map(|note| format!("  {note}")));
    if !failures.is_empty() {
        lines.push("FAIL:".to_owned());
        lines.extend(failures.into_iter().map(|failure| format!("  - {failure}")));
        lines.push("Fix these at the source -- a wrong parameter or a wrong layout position. Do not raise --min-clearance or add a contact declaration just to silence a real overlap.".to_owned());
        return with_records(failed(lines));
    }
    let scope = format!(
        "{} parts, static pose, min-clearance {:.3} mm",
        paths.len(),
        min_clearance
    );
    if records_uncertain {
        lines.push("INCONCLUSIVE: collision measurement interval crosses its limit or geometry hash is missing -- render finer with higher $fn or reduce the mesh pitch/step, then recheck".to_owned());
        return with_records(Outcome::new(
            Verdict::Inconclusive("collisions-uncertain".to_owned()),
            lines,
        ));
    }
    if degraded || pair_degraded {
        lines.push(format!("DEGRADED: no failures found, but some results are unreliable ({scope}). Treat as not checked."));
        return with_records(Outcome::new(
            Verdict::Degraded("mesh-query-unreliable".to_owned()),
            lines,
        ));
    }
    lines.push(format!(
        "OK: no unintended interference and no clearance violations ({scope})."
    ));
    lines.push("Note: this is one static configuration only -- it says nothing about interference through motion or assembly feasibility.".to_owned());
    with_records(Outcome::new(
        if judged_pairs == 0 {
            Verdict::Done
        } else {
            judged_pass(judged_pairs)
        },
        lines,
    ))
}

#[cfg(test)]
mod containment_tests {
    use super::*;

    fn cube(min: f64, max: f64) -> Mesh {
        Mesh {
            vertices: vec![
                [min, min, min],
                [max, min, min],
                [max, max, min],
                [min, max, min],
                [min, min, max],
                [max, min, max],
                [max, max, max],
                [min, max, max],
            ],
            faces: vec![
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
            ],
        }
    }

    fn cylinder(x: f64, radius: f64, segments: usize) -> Mesh {
        let mut vertices = Vec::new();
        for z in [0.0, 1.0] {
            for i in 0..segments {
                let angle = std::f64::consts::TAU * i as f64 / segments as f64;
                vertices.push([x + radius * angle.cos(), radius * angle.sin(), z]);
            }
        }
        let bottom_center = u32::try_from(vertices.len()).unwrap();
        vertices.push([x, 0.0, 0.0]);
        let top_center = u32::try_from(vertices.len()).unwrap();
        vertices.push([x, 0.0, 1.0]);
        let n = u32::try_from(segments).unwrap();
        let mut faces = Vec::new();
        for i in 0..n {
            let next = (i + 1) % n;
            faces.extend([
                [i, next, n + next],
                [i, n + next, n + i],
                [bottom_center, next, i],
                [top_center, n + i, n + next],
            ]);
        }
        Mesh { vertices, faces }
    }

    fn make_pair(a: Mesh, b: Mesh, files_exist: bool) -> (Vec<Part>, Vec<PathBuf>) {
        let paths = [
            std::env::temp_dir().join(format!(
                "collision-record-{}-a.stl",
                scad_core::unique_suffix()
            )),
            std::env::temp_dir().join(format!(
                "collision-record-{}-b.stl",
                scad_core::unique_suffix()
            )),
        ];
        if files_exist {
            for (path, mesh) in paths.iter().zip([&a, &b]) {
                scad_mesh::write_stl(&mut fs::File::create(path).unwrap(), mesh).unwrap();
            }
        }
        let parts = [a, b]
            .into_iter()
            .zip(&paths)
            .map(|(mesh, path)| Part {
                query: std::rc::Rc::new(QueryMesh::new(&mesh).unwrap()),
                prepared: boolean::PreparedSolid::new(&mesh)
                    .ok()
                    .map(std::rc::Rc::new),
                bounds: mesh.metrics().bounds,
                watertight: mesh.topology().is_watertight,
                mesh: std::rc::Rc::new(mesh),
                path: path.clone(),
            })
            .collect();
        (parts, paths.to_vec())
    }

    #[test]
    fn collision_records_cover_pass_fail_and_missing_hash() {
        let (parts, paths) = make_pair(cube(0., 1.), cube(4., 5.), true);
        let (records, uncertain) = collision_records(&parts, &[], &[], 1., 0.05, 10., None);
        assert_eq!(records.len(), 1);
        assert_eq!(records[0]["verdict"], "PASS");
        assert_eq!(records[0]["checker_version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(records[0]["evidence_class"], "BOUNDED");
        assert!(
            (scad_core::num::produced(&records[0]["measured"]["value"]).unwrap() - 27.0_f64.sqrt())
                .abs()
                < 1e-9
        );
        assert_eq!(records[0]["measured"]["limit"], 1.0);
        assert_eq!(
            records[0]["measured"]["uncertainty"]["lo"],
            records[0]["measured"]["value"]
        );
        assert_eq!(
            records[0]["measured"]["uncertainty"]["hi"],
            records[0]["measured"]["value"]
        );
        assert_eq!(records[0]["measured"]["uncertainty"]["bound"], "proven");
        assert_eq!(
            records[0]["resolve"]["limit_source"],
            "--min-clearance option"
        );
        assert!(
            records[0]["derived_from"]["geometry"]
                .as_array()
                .unwrap()
                .iter()
                .all(|geometry| geometry["sha256"]
                    .as_str()
                    .is_some_and(|hash| hash.len() == 64))
        );
        assert!(!uncertain);
        for path in paths {
            let _ = fs::remove_file(path);
        }

        let (parts, paths) = make_pair(cube(0., 3.), cube(0., 3.), false);
        let (records, uncertain) = collision_records(&parts, &[], &[], 3., 0.05, 10., None);
        assert_eq!(records[0]["verdict"], "FAIL", "{records:?}");
        assert_eq!(records[0]["evidence_class"], "BOUNDED");
        assert!(records[0]["location"].is_object(), "{records:?}");
        let overlap = &records[0]["location"]["bbox_mm"];
        for axis in 0..3 {
            let lo = scad_core::num::produced(&overlap[0][axis]).unwrap();
            let hi = scad_core::num::produced(&overlap[1][axis]).unwrap();
            assert!((0.0..=3.0).contains(&lo) && (0.0..=3.0).contains(&hi));
        }
        assert!(
            !uncertain,
            "a missing hash must not hide an established FAIL"
        );
        // Missing traceability must not downgrade an already established FAIL.
        assert!(
            records[0]["derived_from"]["geometry"]
                .as_array()
                .unwrap()
                .iter()
                .any(|g| g["sha256"].is_null())
        );
        let _ = paths;

        let (parts, _) = make_pair(cube(0., 1.), cube(4., 5.), false);
        let (records, uncertain) = collision_records(&parts, &[], &[], 1., 0.05, 10., None);
        assert_eq!(records[0]["verdict"], "INCONCLUSIVE");
        assert!(
            !uncertain,
            "missing traceability changes the record verdict, not the legacy check exit"
        );
    }

    #[test]
    fn declared_collision_limit_is_hashed_and_missing_source_is_inconclusive() {
        let (parts, paths) = make_pair(cube(0., 1.), cube(1., 2.), true);
        let contact = json!([{
            "pair": [
                stem(&parts[0].path),
                stem(&parts[1].path)
            ],
            "expected_interference_mm": [0.0, 0.0],
            "derivation": "touching mesh control"
        }]);
        let requirement = std::env::temp_dir().join(format!(
            "collision-requirement-{}.json",
            scad_core::unique_suffix()
        ));
        fs::write(&requirement, contact.to_string()).unwrap();
        let (records, _) = collision_records(
            &parts,
            contact.as_array().unwrap(),
            &[],
            0.0,
            0.05,
            10.0,
            Some(&requirement),
        );
        assert_eq!(records[0]["verdict"], "PASS", "{records:?}");
        let source_sha = records[0]["derived_from"]["requirement_source"]["sha256"].as_str();
        assert!(source_sha.is_some_and(|sha| {
            sha.len() == 64 && sha.bytes().all(|byte| byte.is_ascii_hexdigit())
        }));

        let missing = requirement.with_extension("missing.json");
        let (records, missing_uncertain) = collision_records(
            &parts,
            contact.as_array().unwrap(),
            &[],
            0.0,
            0.05,
            10.0,
            Some(&missing),
        );
        assert_eq!(records[0]["verdict"], "INCONCLUSIVE", "{records:?}");
        assert!(
            missing_uncertain,
            "a missing requirement hash must affect the check verdict"
        );
        assert_eq!(
            records[0]["derived_from"]["requirement_source"]["sha256"],
            serde_json::Value::Null
        );
        for path in paths {
            let _ = fs::remove_file(path);
        }
        let _ = fs::remove_file(requirement);
    }

    #[test]
    fn failure_text_matches_its_pair_exactly_not_by_substring() {
        let failure = "UNINTENDED INTERFERENCE: forearm.stl <-> base.stl, penetration depth 0.5 mm";
        assert!(failure_names_pair(failure, "forearm.stl <-> base.stl"));
        assert!(!failure_names_pair(failure, "arm.stl <-> base.stl"));
        assert!(failure_names_pair(
            "INSUFFICIENT CLEARANCE: arm.stl <-> base.stl gap 0.2 mm",
            "arm.stl <-> base.stl"
        ));
        assert!(!failure_names_pair(
            "UNVERIFIED overlap: arm.stl <-> base.stl.bak (x)",
            "arm.stl <-> base.stl"
        ));
    }

    #[test]
    fn clean_pair_whose_label_is_a_suffix_of_a_failing_pair_stays_pass() {
        let dir =
            std::env::temp_dir().join(format!("collision-suffix-{}", scad_core::unique_suffix()));
        fs::create_dir_all(&dir).unwrap();
        let make = |name: &str, mesh: Mesh| {
            let path = dir.join(name);
            scad_mesh::write_stl(&mut fs::File::create(&path).unwrap(), &mesh).unwrap();
            Part {
                query: std::rc::Rc::new(QueryMesh::new(&mesh).unwrap()),
                prepared: boolean::PreparedSolid::new(&mesh)
                    .ok()
                    .map(std::rc::Rc::new),
                bounds: mesh.metrics().bounds,
                watertight: mesh.topology().is_watertight,
                mesh: std::rc::Rc::new(mesh),
                path,
            }
        };
        // arm only touches base; forearm digs into base (its failure text ends in "arm.stl <-> base.stl" too).
        let parts = [
            make("arm.stl", cube(1.0, 2.0)),
            make("forearm.stl", cube(-1.0, 0.5)),
            make("base.stl", cube(0.0, 1.0)),
        ];
        let failures = vec![
            "UNINTENDED INTERFERENCE: forearm.stl <-> base.stl, penetration depth 0.500 mm"
                .to_owned(),
        ];
        let (records, _) = collision_records(&parts, &[], &failures, 0.0, 0.05, 0.0, None);
        let verdict_of = |id: &str| {
            records
                .iter()
                .find(|record| record.to_string().contains(id))
                .unwrap_or_else(|| panic!("no record {id}: {records:?}"))["verdict"]
                .clone()
        };
        assert_eq!(verdict_of("collision:arm:base"), "PASS", "{records:?}");
        assert_eq!(verdict_of("collision:forearm:base"), "FAIL", "{records:?}");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn curved_meshes_touching_at_zero_clearance_pass_with_proven_interval() {
        let (parts, paths) = make_pair(cylinder(0.0, 1.0, 48), cylinder(2.0, 1.0, 48), true);
        let (records, uncertain) = collision_records(&parts, &[], &[], 0.0, 0.05, 1.0, None);
        assert_eq!(records.len(), 1, "{records:?}");
        assert_eq!(records[0]["verdict"], "PASS", "{records:?}");
        assert!(records[0].get("location").is_none(), "{records:?}");
        assert_eq!(records[0]["evidence_class"], "BOUNDED");
        assert_eq!(records[0]["measured"]["value"], 0.0);
        assert_eq!(records[0]["measured"]["uncertainty"]["lo"], 0.0);
        assert_eq!(records[0]["measured"]["uncertainty"]["hi"], 0.0);
        assert_eq!(records[0]["measured"]["uncertainty"]["bound"], "proven");
        assert!(!uncertain);
        for path in paths {
            let _ = fs::remove_file(path);
        }
    }

    #[test]
    fn resting_lid_with_remote_screw_hole_facets_has_exact_zero_uncertainty() {
        let body = cube(0.0, 1.0);
        let mut lid = cube(1.0, 2.0);
        // A separate closed, faceted screw-hole-like feature in the same STL makes the
        // overall mesh resolution coarse while leaving the planar contact region unchanged.
        let remote_hole = cylinder(5.0, 0.5, 16);
        let offset = u32::try_from(lid.vertices.len()).unwrap();
        lid.vertices.extend(remote_hole.vertices);
        lid.faces.extend(
            remote_hole
                .faces
                .into_iter()
                .map(|face| face.map(|vertex| vertex + offset)),
        );
        let (parts, paths) = make_pair(body, lid, true);
        let (records, uncertain) = collision_records(&parts, &[], &[], 0.0, 0.05, 1.0, None);

        assert_eq!(records.len(), 1, "{records:?}");
        assert_eq!(records[0]["verdict"], "PASS", "{records:?}");
        assert_eq!(records[0]["evidence_class"], "BOUNDED");
        assert_eq!(records[0]["measured"]["value"], 0.0);
        assert_eq!(records[0]["measured"]["uncertainty"]["lo"], 0.0);
        assert_eq!(records[0]["measured"]["uncertainty"]["hi"], 0.0);
        assert_eq!(records[0]["measured"]["uncertainty"]["bound"], "proven");
        assert!(!uncertain);
        for path in paths {
            let _ = fs::remove_file(path);
        }
    }

    #[test]
    fn static_check_reports_contained_cube_as_eight_cubic_mm_overlap() {
        let inner = cube(4.0, 6.0);
        let housing = cube(0.0, 10.0);
        let parts = [
            Part {
                path: PathBuf::from("cube.stl"),
                query: std::rc::Rc::new(QueryMesh::new(&inner).unwrap()),
                prepared: boolean::PreparedSolid::new(&inner)
                    .ok()
                    .map(std::rc::Rc::new),
                bounds: inner.metrics().bounds,
                watertight: inner.topology().is_watertight,
                mesh: std::rc::Rc::new(inner),
            },
            Part {
                path: PathBuf::from("housing.stl"),
                query: std::rc::Rc::new(QueryMesh::new(&housing).unwrap()),
                prepared: boolean::PreparedSolid::new(&housing)
                    .ok()
                    .map(std::rc::Rc::new),
                bounds: housing.metrics().bounds,
                watertight: housing.topology().is_watertight,
                mesh: std::rc::Rc::new(housing),
            },
        ];
        let (failures, _, _, _) = evaluate_pairs(&parts, &[], 0.0, 0.05, 0.0);
        assert!(
            failures
                .iter()
                .any(|line| line.contains("UNINTENDED INTERFERENCE")),
            "{failures:?}"
        );
        let overlap = boolean::intersection(&parts[0].mesh, &parts[1].mesh)
            .unwrap()
            .metrics()
            .volume;
        assert!((overlap - 8.0).abs() < 1e-6, "overlap={overlap}");
    }

    #[test]
    fn static_check_keeps_cube_inside_closed_hollow_box_clear() {
        let inner = cube(0.0, 2.0);
        let mut hollow = cube(-10.0, 10.0);
        let cavity = cube(-6.0, 6.0);
        let offset = u32::try_from(hollow.vertices.len()).unwrap();
        hollow.vertices.extend(cavity.vertices);
        hollow
            .faces
            .extend(cavity.faces.into_iter().map(|mut face| {
                face.reverse();
                face.map(|index| index + offset)
            }));

        let make_part = |path: &str, mesh: Mesh| {
            let prepared = boolean::PreparedSolid::new(&mesh)
                .ok()
                .map(std::rc::Rc::new);
            Part {
                path: PathBuf::from(path),
                query: std::rc::Rc::new(QueryMesh::new(&mesh).unwrap()),
                prepared,
                bounds: mesh.metrics().bounds,
                watertight: mesh.topology().is_watertight,
                mesh: std::rc::Rc::new(mesh),
            }
        };
        let parts = [
            make_part("cube.stl", inner),
            make_part("hollow.stl", hollow),
        ];
        let (failures, _, _, _) = evaluate_pairs(&parts, &[], 0.0, 0.05, 0.0);
        assert!(failures.is_empty(), "{failures:?}");
    }

    #[test]
    fn piece_depth_measures_cube_thickness_and_keeps_sign_independent_normals() {
        let cube = cube(0.0, 2.0);
        assert!((piece_depth(&cube).unwrap() - 2.0).abs() < 1e-4);
        let mut stretched = cube.clone();
        for vertex in &mut stretched.vertices {
            vertex[2] *= 3.0;
        }
        assert!((piece_depth(&stretched).unwrap() - 2.0).abs() < 1e-4);
    }

    #[test]
    fn distance_thresholds_and_reach_boundary_are_reported_exactly() {
        let make_part = |path: &str, mesh: Mesh| {
            let mesh = std::rc::Rc::new(mesh);
            Part {
                path: path.into(),
                query: std::rc::Rc::new(QueryMesh::new(&mesh).unwrap()),
                prepared: None,
                bounds: mesh.metrics().bounds,
                watertight: mesh.topology().is_watertight,
                mesh,
            }
        };
        let parts = [
            make_part("a.stl", cube(0.0, 1.0)),
            make_part("b.stl", {
                let mut m = cube(0.0, 1.0);
                for v in &mut m.vertices {
                    v[0] += 1.2;
                }
                m
            }),
        ];
        let (failures, notes, degraded, _) = evaluate_pairs(&parts, &[], 0.25, 0.05, 0.2);
        assert!(failures.iter().any(|line| line == "INSUFFICIENT CLEARANCE: a.stl <-> b.stl gap 0.200 mm < required 0.250 mm -- Hint: open the gap at the source (move or resize one part), do not lower --min-clearance"), "{failures:?}");
        assert!(notes.iter().any(|line| line == "pairs: 1 of 1 clear pairs distance-tested exactly (the rest have bounding boxes more than 0.250 mm apart)"), "{notes:?}");
        assert!(!degraded);
        let (failures, notes, _, _) = evaluate_pairs(&parts, &[], 0.0, 0.05, 0.25);
        assert!(failures.is_empty(), "{failures:?}");
        assert!(
            notes
                .iter()
                .any(|line| line.starts_with("NEAR MISS: a.stl <-> b.stl gap 0.200 mm")),
            "{notes:?}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatting_and_contact_matching_preserve_python_text_and_order_independence() {
        assert_eq!(py_float(2.0), "2.0");
        assert_eq!(py_float(0.125), "0.125");
        assert_eq!(stem(Path::new("Frame.STL")), "Frame");
        let mut contact = json!({"pair": ["frame", "bolt"], "joint_type":"press_fit"});
        let paths = [PathBuf::from("bolt.stl"), PathBuf::from("FRAME.stl")];
        resolve_contacts(std::slice::from_mut(&mut contact), &paths).unwrap();
        assert!(
            match_contact(
                std::slice::from_ref(&contact),
                Path::new("bolt.stl"),
                Path::new("FRAME.stl")
            )
            .is_some()
        );
        assert!(
            match_contact(&[contact], Path::new("other.stl"), Path::new("FRAME.stl")).is_none()
        );
        assert_eq!(joint(&json!({"joint_type":"sliding"})), "sliding");
        assert_eq!(joint(&Value::Null), "declared");
    }

    #[test]
    fn contact_naming_case_only_duplicate_stls_is_an_ambiguous_usage_error() {
        // Two directories: a case-insensitive file system cannot hold Arm.stl and arm.stl.
        let dir =
            std::env::temp_dir().join(format!("scad-coll-dup-{}", scad_core::unique_suffix()));
        let paths: Vec<PathBuf> = [
            ("a/Arm.stl", 0.0),
            ("b/arm.stl", 50.0),
            ("c/base.stl", 100.0),
        ]
        .iter()
        .map(|(name, x)| {
            let path = dir.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let mesh = box_mesh(10.0, 10.0, 10.0, |p| [p[0] + x, p[1], p[2]]);
            scad_mesh::write_stl(&mut fs::File::create(&path).unwrap(), &mesh).unwrap();
            path
        })
        .collect();
        let joints = dir.join("joints.json");
        fs::write(&joints, r#"{"contacts":[{"pair":["ARM","base"]}]}"#).unwrap();
        let out = run(&paths, 0.0, Some(&joints), false, 0.05, 0.2);
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(EXIT_MAP.code_for(&out.verdict), 4, "{out:?}");
        assert!(all_lines(&out).contains("ambiguous"), "{out:?}");
    }

    #[test]
    fn contact_pair_requires_both_names_to_match() {
        let contact = json!({"pair": ["frame", "bolt"]});
        assert!(
            match_contact(&[contact], Path::new("frame.stl"), Path::new("other.stl")).is_none()
        );
    }

    #[test]
    fn bounds_helpers_keep_dimensions_and_boundary_inclusion() {
        assert_eq!(
            extents([[1.0, -2.0, 3.0], [4.0, 2.0, 8.0]]),
            [3.0, 4.0, 5.0]
        );
        let mesh = Mesh {
            vertices: vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
            ],
            faces: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
        };
        let shared_mesh = std::rc::Rc::new(mesh);
        let shared_query = std::rc::Rc::new(QueryMesh::new(&shared_mesh).unwrap());
        let a = Part {
            path: "a.stl".into(),
            mesh: shared_mesh.clone(),
            query: shared_query.clone(),
            prepared: None,
            watertight: false,
            bounds: Some([[0.0, 0.0, 0.0], [1.0, 1.0, 1.0]]),
        };
        let b = Part {
            path: "b.stl".into(),
            mesh: a.mesh.clone(),
            query: a.query.clone(),
            prepared: None,
            watertight: false,
            bounds: Some([[4.0, 5.0, 1.0], [5.0, 6.0, 2.0]]),
        };
        assert!((bounds_gap(&a, &b).unwrap() - 5.0).abs() < 1e-12);
        let region = Region {
            volume: 1.0,
            bounds: [[1.0, 0.0, 0.0], [2.0, 1.0, 1.0]],
        };
        assert!(bbox_inside(
            &region,
            [[1.0, 0.0, 0.0], [2.0, 1.0, 1.0]],
            0.0
        ));
        assert!(intersects(
            region.bounds,
            [[2.0, 1.0, 1.0], [3.0, 2.0, 2.0]]
        ));
        assert!(!intersects(
            region.bounds,
            [[2.01, 1.0, 1.0], [3.0, 2.0, 2.0]]
        ));
        assert_eq!(
            value_bounds(&json!([[0, 1, 2], [3, 4, 5]])).unwrap(),
            [[0.0, 1.0, 2.0], [3.0, 4.0, 5.0]]
        );
        assert!(value_bounds(&json!([[0, 1, 2]])).is_none());
    }

    #[test]
    fn usage_for_fewer_than_two_meshes_uses_degraded_checker_exit_map() {
        let outcome = run(&[], 0.0, None, false, 0.05, 0.2);
        assert!(matches!(outcome.verdict, Verdict::Usage(_)));
        assert_eq!(EXIT_MAP.code_for(&outcome.verdict), 4);
        let two = [PathBuf::from("a.stl"), PathBuf::from("b.stl")];
        for (clear, touch, near) in [
            (f64::NAN, 0.05, 0.2),
            (-1.0, 0.05, 0.2),
            (0.0, f64::NAN, 0.2),
            (0.0, 0.05, f64::INFINITY),
        ] {
            let outcome = run(&two, clear, None, false, touch, near);
            assert!(
                matches!(outcome.verdict, Verdict::Usage(ref m) if m.contains("finite")),
                "{clear} {touch} {near}"
            );
        }
    }

    /// Closed box [0,x]x[0,y]x[0,z] (outward winding), each vertex mapped by `f`.
    fn box_mesh(x: f64, y: f64, z: f64, f: impl Fn([f64; 3]) -> [f64; 3]) -> Mesh {
        let v = [
            [0., 0., 0.],
            [x, 0., 0.],
            [x, y, 0.],
            [0., y, 0.],
            [0., 0., z],
            [x, 0., z],
            [x, y, z],
            [0., y, z],
        ];
        Mesh {
            vertices: v.iter().map(|p| f(*p)).collect(),
            faces: vec![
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
            ],
        }
    }

    #[test]
    fn h4_non_convex_piece_depth_is_the_deepest_ray_of_each_coplanar_group() {
        // H4 253:53 and 273:17 (bench/H4_MUTANTS.md): an L-shaped piece (10x10x2 base, 2x10x8 upright
        // standing on it) plus a small cube turned 45 deg about Z. Grouping coplanar faces takes the
        // deepest ray per group (8 mm through the upright); without grouping the thinnest wall (2 mm)
        // wins, and the cube's small tilted groups (1 mm) must stay below the 10 % area cut.
        let (c, s) = std::f64::consts::FRAC_PI_4.sin_cos();
        let parts = [
            box_mesh(10.0, 10.0, 2.0, |p| p),
            box_mesh(2.0, 10.0, 8.0, |[x, y, z]| [x, y, z + 2.0]),
            box_mesh(1.0, 1.0, 1.0, |[x, y, z]| {
                [20.0 + x * c - y * s, x * s + y * c, z]
            }),
        ];
        let mut piece = Mesh {
            vertices: Vec::new(),
            faces: Vec::new(),
        };
        for part in parts {
            let offset = u32::try_from(piece.vertices.len()).unwrap();
            piece.vertices.extend(part.vertices);
            piece
                .faces
                .extend(part.faces.iter().map(|f| f.map(|v| v + offset)));
        }
        let depth = piece_depth(&piece).unwrap();
        assert!((depth - 8.0).abs() < 1e-3, "depth {depth}");
    }

    #[test]
    fn piece_depth_measures_true_thickness_of_a_tilted_slab() {
        // 10 x 10 x 2 slab tilted 45 deg about X: its bbox is ~8.49 mm thin, the slab itself 2 mm
        let (c, s) = (
            std::f64::consts::FRAC_PI_4.cos(),
            std::f64::consts::FRAC_PI_4.sin(),
        );
        let slab = box_mesh(10.0, 10.0, 2.0, |[x, y, z]| {
            [x, y * c - z * s, y * s + z * c]
        });
        let depth = piece_depth(&slab).unwrap();
        assert!((depth - 2.0).abs() < 1e-3, "depth {depth}");
        assert_eq!(dot([1.0, 2.0, 3.0], [4.0, 5.0, 6.0]), 32.0);
        let got = bounded_depth_geometry(None, Some(&slab), 1e6, None, 2e6, None).unwrap();
        assert!((got - 2.0).abs() < 1e-3, "bounded {got}");
        // H4 (bundle A): three different extents turned off every axis; the least is 3 mm.
        let n = 14.0_f64.sqrt();
        let (x, y, z) = (1.0 / n, 2.0 / n, 3.0 / n);
        let (s, c) = 37.0_f64.to_radians().sin_cos();
        let k = 1.0 - c;
        let r = [
            [c + x * x * k, x * y * k - z * s, x * z * k + y * s],
            [y * x * k + z * s, c + y * y * k, y * z * k - x * s],
            [z * x * k - y * s, z * y * k + x * s, c + z * z * k],
        ];
        for (dims, least) in [
            ([8.0, 5.0, 3.0], 3.0),
            ([3.0, 8.0, 5.0], 3.0),
            ([5.0, 3.0, 8.0], 3.0),
        ] {
            let block = box_mesh(dims[0], dims[1], dims[2], |p| {
                std::array::from_fn(|i| r[i][0] * p[0] + r[i][1] * p[1] + r[i][2] * p[2])
            });
            let depth = piece_depth(&block).unwrap();
            assert!((depth - least).abs() < 1e-3, "{dims:?}: depth {depth}");
        }
    }

    fn cuboid(lo: [f64; 3], hi: [f64; 3]) -> Mesh {
        box_mesh(hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2], |p| {
            std::array::from_fn(|axis| p[axis] + lo[axis])
        })
    }

    /// The thickness-based depth and the second look for a pair of parts.
    fn depths(a: &Mesh, b: &Mesh) -> (f64, Option<f64>) {
        let inter = boolean::intersection(a, b).unwrap();
        let (qa, qb) = (QueryMesh::new(a).unwrap(), QueryMesh::new(b).unwrap());
        let id = QueryPose::IDENTITY;
        (
            bounded_depth(None, Some(&inter), a, b).unwrap(),
            buried_depth(Some(&inter), [(&qa, &id), (&qb, &id)]),
        )
    }

    #[test]
    fn buried_depth_measures_past_the_thickness_of_one_part() {
        let block = cuboid([0.0; 3], [20.0; 3]);
        for (name, part, thin, buried) in [
            (
                "fin",
                cuboid([8.0, 9.8, 2.0], [30.0, 10.2, 18.0]),
                0.4,
                12.0,
            ),
            // the 0.4 x 0.4 mm tip is under a tenth of the prong's side faces
            (
                "prong",
                cuboid([8.0, 9.8, 9.8], [30.0, 10.2, 10.2]),
                0.4,
                12.0,
            ),
            // right through: only the block's own 20 mm is left to measure
            (
                "through",
                cuboid([-5.0, 9.8, 2.0], [25.0, 10.2, 18.0]),
                0.4,
                20.0,
            ),
        ] {
            let (depth, second) = depths(&block, &part);
            assert!((depth - thin).abs() < 1e-3, "{name}: {depth}");
            let second = second.unwrap();
            assert!((second - buried).abs() < 1e-3, "{name}: {second}");
        }
    }

    #[test]
    fn buried_depth_leaves_spans_between_two_parts_alone() {
        let block = cuboid([0.0; 3], [20.0; 3]);
        // flush with the block's side y = 0, so 0.4 mm along y does separate them
        let flush = cuboid([8.0, 0.0, 2.0], [30.0, 0.4, 18.0]);
        let slab = cuboid([19.6, 0.0, 0.0], [39.6, 20.0, 20.0]);
        for (name, a, b, thin) in [
            ("flush", &block, &flush, 0.4),
            ("slab04", &block, &slab, 0.4),
        ] {
            let (depth, second) = depths(a, b);
            assert!((depth - thin).abs() < 1e-3, "{name}: {depth}");
            assert_eq!(second, None, "{name}");
        }
    }

    #[test]
    fn swallowed_part_reports_the_exit_distance_not_the_overlap_thickness() {
        // a 10 x 10 x 2 plate fully inside a block: the overlap is the whole plate, so the
        // depth to clear it is the shortest way out of the block (7 mm down in Z), not 2 mm
        let plate = box_mesh(10.0, 10.0, 2.0, |p| p);
        let plate_bounds = [[0.0, 0.0, 0.0], [10.0, 10.0, 2.0]];
        let block_bounds = [[-1.0, -1.0, -5.0], [11.0, 11.0, 20.0]];
        let got = bounded_depth_geometry(
            None,
            Some(&plate),
            200.0,
            Some(plate_bounds),
            12.0 * 12.0 * 25.0,
            Some(block_bounds),
        )
        .unwrap();
        assert!((got - 7.0).abs() < 1e-9, "exit {got}");
        // a part only half swallowed keeps the measured thickness
        let got = bounded_depth_geometry(
            None,
            Some(&plate),
            400.0,
            Some([[0.0, 0.0, 0.0], [10.0, 10.0, 4.0]]),
            12.0 * 12.0 * 25.0,
            Some(block_bounds),
        )
        .unwrap();
        assert!((got - 2.0).abs() < 1e-3, "partial {got}");
    }

    #[test]
    fn verdict_count_includes_far_pairs_cleared_by_broad_phase() {
        let (dir, paths) = boxes(&[
            ("a", [0., 0., 0.], [1., 1., 1.]),
            ("b", [10., 0., 0.], [1., 1., 1.]),
            ("c", [20., 0., 0.], [1., 1., 1.]),
        ]);
        let outcome = run(&paths, 0.0, None, false, 0.2, 0.5);
        assert_eq!(
            outcome.verdict,
            Verdict::Passed(scad_core::Checked::new(3).unwrap())
        );
        let _ = fs::remove_dir_all(dir);
    }

    /// Write axis-aligned boxes as STL files `<name>.stl` in a fresh temp dir; return the dir and paths.
    fn boxes(specs: &[(&str, [f64; 3], [f64; 3])]) -> (PathBuf, Vec<PathBuf>) {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "scad-collisions-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        let paths = specs
            .iter()
            .map(|(name, min, size)| {
                let mesh = box_mesh(size[0], size[1], size[2], |p| {
                    [p[0] + min[0], p[1] + min[1], p[2] + min[2]]
                });
                let path = dir.join(format!("{name}.stl"));
                scad_mesh::write_stl(&mut fs::File::create(&path).unwrap(), &mesh).unwrap();
                path
            })
            .collect();
        (dir, paths)
    }

    fn all_lines(out: &Outcome) -> String {
        out.lines.join("\n") + "\n" + &out.stderr_lines.join("\n")
    }

    #[test]
    fn tilted_corner_contact_depth_exceeds_declared_window() {
        let dir = std::env::temp_dir().join(format!(
            "scad-collision-depth-{}",
            scad_core::unique_suffix()
        ));
        fs::create_dir_all(&dir).unwrap();
        let (c, s) = (0.6f64.cos(), 0.6f64.sin());
        let a = box_mesh(10., 10., 10., |p| p);
        let b = box_mesh(10., 10., 10., move |p| {
            let (x, y) = (p[0] - 5.0, p[1] - 5.0);
            [
                c * x - s * y + 5.0 + 10.0 * (c + s) / 2.0 + 5.0 - 1.0,
                s * x + c * y + 5.0,
                p[2] + 1.0,
            ]
        });
        let mut paths = Vec::new();
        for (name, mesh) in [("a", a), ("b", b)] {
            let path = dir.join(format!("{name}.stl"));
            scad_mesh::write_stl(&mut fs::File::create(&path).unwrap(), &mesh).unwrap();
            paths.push(path);
        }
        let joints = dir.join("joints.json");
        fs::write(&joints, r#"{"contacts": [{"pair": ["a", "b"], "joint_type": "press_fit", "expected_interference_mm": [0.0, 0.9], "derivation": "test"}]}"#).unwrap();
        let out = run(&paths, 0.0, Some(&joints), false, 0.2, 0.5);
        let all = all_lines(&out);
        let _ = fs::remove_dir_all(dir);
        assert!(matches!(out.verdict, Verdict::Fail), "{all}");
        assert!(
            all.contains("measured penetration depth is 1.000 mm"),
            "{all}"
        );
    }

    #[test]
    fn tilted_corner_contact_depth_can_exceed_geometric_intersection_depth() {
        let id = QueryPose::IDENTITY;
        let a = box_mesh(10., 10., 10., |p| p);
        let (c, s) = (0.6f64.cos(), 0.6f64.sin());
        let b = box_mesh(10., 10., 10., move |p| {
            let (x, y) = (p[0] - 5.0, p[1] - 5.0);
            [
                c * x - s * y + 5.0 + 10.0 * (c + s) / 2.0 + 5.0 - 1.0,
                s * x + c * y + 5.0,
                p[2] + 1.0,
            ]
        });
        let qa = QueryMesh::new(&a).unwrap();
        let qb = QueryMesh::new(&b).unwrap();
        let contact_depth = contact(&qa, &id, &qb, &id, 0.0)
            .ok()
            .flatten()
            .map(|hit| -hit.signed_distance)
            .expect("tilted corner contact");
        let intersection = boolean::intersection(&a, &b).expect("intersection mesh");
        let measured = bounded_depth(Some(contact_depth), Some(&intersection), &a, &b).unwrap();
        let geometric = bounded_depth(None, Some(&intersection), &a, &b).unwrap();
        assert!(
            measured > geometric + 0.1,
            "contact {measured:.3} mm should exceed geometric depth {geometric:.3} mm"
        );
    }

    #[test]
    #[ignore = "Optional audit case: 5 µm slab overlap is currently rounded into the declared zero-depth contact"]
    fn declared_zero_interference_contact_rejects_a_five_micron_overlap() {
        let (dir, paths) = boxes(&[
            ("a", [0., 0., 0.], [10., 10., 10.]),
            ("b", [9.995, 0., 0.], [10., 10., 10.]),
        ]);
        let joints = dir.join("joints.json");
        fs::write(&joints, r#"{"contacts": [{"pair": ["a", "b"], "joint_type": "resting", "expected_interference_mm": [0.0, 0.0], "derivation": "test"}]}"#).unwrap();
        let out = run(&paths, 0.0, Some(&joints), false, 0.2, 0.5);
        let all = all_lines(&out);
        let _ = fs::remove_dir_all(dir);
        assert!(matches!(out.verdict, Verdict::Fail), "{all}");
    }

    // H4 (bundle A): a press fit that never touches fails (`lo > 0.0` flipped or the
    // `!unverified` guard dropped let it pass).
    #[test]
    fn declared_press_fit_that_does_not_touch_is_missing_interference() {
        let (dir, paths) = boxes(&[
            ("a", [0., 0., 0.], [10., 10., 10.]),
            ("b", [11., 0., 0.], [10., 10., 10.]),
        ]);
        let joints = dir.join("joints.json");
        fs::write(&joints, r#"{"contacts": [{"pair": ["a", "b"], "joint_type": "press_fit", "expected_interference_mm": [0.5, 2.0], "derivation": "test"}]}"#).unwrap();
        let out = run(&paths, 0.0, Some(&joints), false, 0.2, 0.5);
        let all = all_lines(&out);
        assert!(matches!(out.verdict, Verdict::Fail), "{all}");
        assert!(all.contains("MISSING INTERFERENCE"), "{all}");
        let _ = fs::remove_dir_all(dir);
    }

    // H4 (bundle A): an open (not watertight) part is never a PASS: apart it is DEGRADED
    // (`degraded || pair_degraded` turned into `&&` passed it), overlapping it fails on the
    // distance test (an open mesh has no overlap volume).
    #[test]
    fn open_part_is_degraded_apart_and_fails_when_it_overlaps() {
        for (x, fail) in [(11.0, false), (9.0, true)] {
            let (dir, paths) = boxes(&[
                ("a", [0., 0., 0.], [10., 10., 10.]),
                ("b", [x, 0., 0.], [10., 10., 10.]),
            ]);
            let mut open = scad_mesh::load(&paths[1]).unwrap();
            open.faces.drain(2..4); // the top face: the side entering `a` stays closed
            scad_mesh::write_stl(&mut fs::File::create(&paths[1]).unwrap(), &open).unwrap();
            let out = run(&paths, 0.0, None, false, 0.2, 0.5);
            let all = all_lines(&out);
            if fail {
                // No boolean for an open mesh, and parry reads the crossing as zero depth: the pair
                // falls through to the distance test, gap 0, an undeclared touch.
                assert!(matches!(out.verdict, Verdict::Fail), "{all}");
                assert!(all.contains("CANDIDATE INTENTIONAL TOUCH"), "{all}");
            } else {
                assert!(matches!(out.verdict, Verdict::Degraded(_)), "{all}");
            }
            let _ = fs::remove_dir_all(dir);
        }
    }

    type BoxSpec<'a> = (&'a str, &'a [([f64; 3], [f64; 3])]);

    /// Write meshes (each a union of disjoint boxes `(min, size)`) as named parts.
    fn multi_boxes(specs: &[BoxSpec<'_>], joints: &str) -> (PathBuf, Vec<PathBuf>, PathBuf) {
        let (dir, _) = boxes(&[]);
        let paths = specs
            .iter()
            .map(|(name, pieces)| {
                let mut mesh = Mesh {
                    vertices: Vec::new(),
                    faces: Vec::new(),
                };
                for (min, size) in *pieces {
                    let piece = box_mesh(size[0], size[1], size[2], |p| {
                        [p[0] + min[0], p[1] + min[1], p[2] + min[2]]
                    });
                    let base = u32::try_from(mesh.vertices.len()).unwrap();
                    mesh.vertices.extend(piece.vertices);
                    mesh.faces
                        .extend(piece.faces.iter().map(|f| f.map(|i| i + base)));
                }
                let path = dir.join(format!("{name}.stl"));
                scad_mesh::write_stl(&mut fs::File::create(&path).unwrap(), &mesh).unwrap();
                path
            })
            .collect();
        let path = dir.join("joints.json");
        fs::write(&path, joints).unwrap();
        (dir, paths, path)
    }

    // H4 (bundle A): with the overlap regions dropped (`intersection_regions` -> None or empty)
    // forbidden_regions, expected_bounds and the single-region rule never fired, so a declared
    // press fit hid an unrelated second overlap.
    #[test]
    fn declared_contact_region_rules_each_fail_and_pass_on_their_own_geometry() {
        let a: &[([f64; 3], [f64; 3])] = &[([0., 0., 0.], [20., 10., 10.])];
        // b: two pins, each 1 mm into a's top face, 10 mm apart
        let b: &[([f64; 3], [f64; 3])] =
            &[([2., 3., 9.], [4., 4., 6.]), ([14., 3., 9.], [4., 4., 6.])];
        let window = r#""pair": ["a", "b"], "joint_type": "press_fit", "expected_interference_mm": [0, 2], "derivation": "test""#;
        for (extra, verdict_fail, text) in [
            ("", true, "MULTIPLE DISJOINT CONTACT REGIONS"),
            (
                r#", "multi_region_ok": true"#,
                false,
                "OK (intentional press_fit)",
            ),
            (
                r#", "multi_region_ok": true, "forbidden_regions": [[[13, 0, 0], [19, 10, 10]]]"#,
                true,
                "CONTACT IN FORBIDDEN REGION",
            ),
            (
                r#", "multi_region_ok": true, "expected_bounds": [[0, 0, 8], [8, 10, 10]]"#,
                true,
                "UNAUTHORIZED CONTACT REGION",
            ),
            (
                r#", "multi_region_ok": true, "expected_bounds": [[0, 0, 8], [20, 10, 10]]"#,
                false,
                "2 contact region(s)",
            ),
        ] {
            let (dir, paths, joints) = multi_boxes(
                &[("a", a), ("b", b)],
                &format!(r#"{{"contacts": [{{{window}{extra}}}]}}"#),
            );
            let out = run(&paths, 0.0, Some(&joints), false, 0.2, 0.5);
            let all = all_lines(&out);
            assert_eq!(
                matches!(out.verdict, Verdict::Fail),
                verdict_fail,
                "{extra}: {all}"
            );
            assert!(all.contains(text), "{extra}: {all}");
            let _ = fs::remove_dir_all(dir);
        }
    }

    // H4 (bundle A): a compact 3 x 4 x 4 mm overlap turned off-axis. Its mean thickness 2V/A is
    // 1.2 mm, so the reported depth rests on `piece_depth` (3 mm): a weaker piece depth would let
    // the 0-2 mm press fit pass.
    #[test]
    fn compact_rotated_overlap_reports_its_least_thickness() {
        let n = 14.0_f64.sqrt();
        let (x, y, z) = (1.0 / n, 2.0 / n, 3.0 / n);
        let (s, c) = 37.0_f64.to_radians().sin_cos();
        let k = 1.0 - c;
        let r = [
            [c + x * x * k, x * y * k - z * s, x * z * k + y * s],
            [y * x * k + z * s, c + y * y * k, y * z * k - x * s],
            [z * x * k - y * s, z * y * k + x * s, c + z * z * k],
        ];
        let (dir, _) = boxes(&[]);
        let mut paths = Vec::new();
        for (name, o) in [("a", [0.0, 0.0, 0.0]), ("b", [7.0, 6.0, 6.0])] {
            let mesh = box_mesh(10.0, 10.0, 10.0, |p| {
                let p = [p[0] + o[0], p[1] + o[1], p[2] + o[2]];
                std::array::from_fn(|i| r[i][0] * p[0] + r[i][1] * p[1] + r[i][2] * p[2])
            });
            let path = dir.join(format!("{name}.stl"));
            scad_mesh::write_stl(&mut fs::File::create(&path).unwrap(), &mesh).unwrap();
            paths.push(path);
        }
        let joints = dir.join("joints.json");
        fs::write(&joints, r#"{"contacts": [{"pair": ["a", "b"], "joint_type": "press_fit", "expected_interference_mm": [0, 2], "derivation": "test"}]}"#).unwrap();
        let out = run(&paths, 0.0, Some(&joints), false, 0.2, 0.5);
        let all = all_lines(&out);
        assert!(matches!(out.verdict, Verdict::Fail), "{all}");
        assert!(
            all.contains("DECLARED INTERFERENCE OUT OF RANGE") && all.contains("depth is 3.0"),
            "{all}"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn undeclared_overlap_reports_the_measured_penetration_depth() {
        let (dir, paths) = boxes(&[
            ("a", [0., 0., 0.], [10., 10., 10.]),
            ("b", [9., 0., 0.], [10., 10., 10.]),
        ]);
        let out = run(&paths, 0.0, None, false, 0.2, 0.5);
        assert!(matches!(out.verdict, Verdict::Fail), "{out:?}");
        let text = all_lines(&out);
        assert!(
            text.contains("UNINTENDED INTERFERENCE") && text.contains("penetration depth 1.000 mm"),
            "{text}"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn exact_undeclared_contact_reports_zero_penetration_depth() {
        let (dir, paths) = boxes(&[
            ("a", [0., 0., 0.], [10., 10., 10.]),
            ("b", [10., 0., 0.], [10., 10., 10.]),
        ]);
        let out = run(&paths, 0.0, None, false, 0.2, 0.5);
        let text = all_lines(&out);
        assert!(matches!(out.verdict, Verdict::Fail), "{text}");
        assert!(
            text.contains("CANDIDATE INTENTIONAL TOUCH")
                && text.contains("penetration depth 0.000 mm"),
            "{text}"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn declared_interference_window_is_enforced_on_both_sides() {
        for (overlap, inside) in [(0.2, false), (1.0, true), (3.0, false)] {
            let (dir, paths) = boxes(&[
                ("a", [0., 0., 0.], [10., 10., 10.]),
                ("b", [10.0 - overlap, 0., 0.], [10., 10., 10.]),
            ]);
            let joints = dir.join("joints.json");
            fs::write(
                &joints,
                r#"{"contacts": [{"pair": ["a", "b"], "joint_type": "press_fit", "expected_interference_mm": [0.5, 2.0], "derivation": "test"}]}"#,
            )
            .unwrap();
            let out = run(&paths, 0.0, Some(&joints), false, 0.2, 0.5);
            let text = all_lines(&out);
            assert_eq!(
                text.contains("DECLARED INTERFERENCE OUT OF RANGE"),
                !inside,
                "overlap {overlap}: {text}"
            );
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn clearance_bands_near_miss_and_far_pairs_at_their_edges() {
        // gap exactly the near-miss tolerance: still distance-tested and flagged as a near miss
        let (dir, paths) = boxes(&[
            ("a", [0., 0., 0.], [10., 10., 10.]),
            ("b", [10.5, 0., 0.], [10., 10., 10.]),
        ]);
        let out = run(&paths, 0.0, None, false, 0.2, 0.5);
        let text = all_lines(&out);
        assert!(
            text.contains("NEAR MISS") && text.contains("gap 0.500 mm"),
            "{text}"
        );
        assert!(text.contains("pairs: 1 of 1 clear pairs"), "{text}");
        let _ = fs::remove_dir_all(dir);
        // gap exactly the required clearance: neither a clearance failure nor a near miss
        let (dir, paths) = boxes(&[
            ("a", [0., 0., 0.], [10., 10., 10.]),
            ("b", [11.0, 0., 0.], [10., 10., 10.]),
        ]);
        let out = run(&paths, 1.0, None, false, 0.2, 0.5);
        let text = all_lines(&out);
        assert!(out.verdict.is_pass(), "{text}");
        assert!(
            !text.contains("NEAR MISS") && !text.contains("INSUFFICIENT CLEARANCE"),
            "{text}"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn declared_window_holds_when_the_assembly_is_rotated() {
        // H5 finding: rotated off-axis, the parry contact depth of a 3 mm plate overlap read
        // 0.000 mm and a press fit declared at 0-0.5 mm passed (volume 15 % of a part, under the
        // 25 % swallowed-part rule). The overlap thickness must not depend on the frame.
        let n = 14.0_f64.sqrt();
        let (x, y, z) = (1.0 / n, 2.0 / n, 3.0 / n);
        for degrees in [0.0_f64, 5.0, 37.0] {
            let (s, c) = degrees.to_radians().sin_cos();
            let k = 1.0 - c;
            let r = [
                [c + x * x * k, x * y * k - z * s, x * z * k + y * s],
                [y * x * k + z * s, c + y * y * k, y * z * k - x * s],
                [z * x * k - y * s, z * y * k + x * s, c + z * z * k],
            ];
            let dir = std::env::temp_dir().join(format!(
                "scad-collisions-rotated-{}-{}",
                std::process::id(),
                degrees.to_bits()
            ));
            fs::create_dir_all(&dir).unwrap();
            let mut paths = Vec::new();
            for (name, z0) in [("a", 0.0), ("b", 17.0)] {
                let mesh = box_mesh(100.0, 100.0, 20.0, |p| {
                    let p = [p[0], p[1], p[2] + z0];
                    std::array::from_fn(|i| r[i][0] * p[0] + r[i][1] * p[1] + r[i][2] * p[2])
                });
                let path = dir.join(format!("{name}.stl"));
                scad_mesh::write_stl(&mut fs::File::create(&path).unwrap(), &mesh).unwrap();
                paths.push(path);
            }
            let joints = dir.join("joints.json");
            fs::write(
                &joints,
                r#"{"contacts": [{"pair": ["a", "b"], "joint_type": "press_fit", "expected_interference_mm": [0, 0.5], "derivation": "test"}]}"#,
            )
            .unwrap();
            let out = run(&paths, 0.0, Some(&joints), false, 0.2, 0.5);
            let text = all_lines(&out);
            assert!(
                matches!(out.verdict, Verdict::Fail),
                "{degrees} deg: {text}"
            );
            assert!(
                text.contains("DECLARED INTERFERENCE OUT OF RANGE"),
                "{degrees} deg: {text}"
            );
            let _ = fs::remove_dir_all(dir);
        }
    }
}

#[cfg(test)]
mod formula_registry_tests {
    use super::aabb_gap;
    #[test]
    fn formula_col_007_reference_aabb_gap() {
        let a: [[f64; 3]; 2] = [[0., 0., 0.], [1., 1., 1.]];
        let b: [[f64; 3]; 2] = [[4., 5., 0.5], [6., 7., 2.]];
        assert_eq!(aabb_gap(a, b), 5.);
    }
    #[test]
    fn formula_col_007_negative_overlapping_boxes_zero_gap() {
        let a: [[f64; 3]; 2] = [[0., 0., 0.], [1., 1., 1.]];
        let b: [[f64; 3]; 2] = [[0.5, 0.5, 0.5], [2., 2., 2.]];
        assert_eq!(aabb_gap(a, b), 0.);
    }
}

#[cfg(test)]
mod judged_count_contract_tests {
    use super::{Verdict, judged_pass};

    #[test]
    fn judged_count_is_preserved_and_zero_is_done() {
        assert_eq!(
            judged_pass(2),
            Verdict::Passed(scad_core::Checked::new(2).unwrap())
        );
        assert_eq!(judged_pass(0), Verdict::Done);
    }
}

fn judged_pass(count: usize) -> Verdict {
    scad_core::Checked::new(count).map_or(Verdict::Done, Verdict::Passed)
}
