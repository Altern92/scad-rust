use scad_core::{ExitMap, Outcome, Verdict, num};
use scad_mesh::{
    Containment, Mesh, Point, boolean,
    query::{QueryMesh, QueryPose},
};
use serde_json::Value;
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[("gauge", 5)],
};

#[derive(Clone, Debug)]
struct Bore {
    name: Value,
    part: String,
    start: Point,
    end: Point,
    step_mm: f64,
    diameter: Option<f64>,
}

fn python_string(value: &Value) -> String {
    match value {
        Value::Null => "None".to_owned(),
        Value::Bool(value) => {
            if *value {
                "True".to_owned()
            } else {
                "False".to_owned()
            }
        }
        Value::Number(value) => value.to_string(),
        Value::String(value) => value.clone(),
        Value::Array(_) | Value::Object(_) => python_repr(value),
    }
}

fn python_repr(value: &Value) -> String {
    match value {
        Value::Null => "None".to_owned(),
        Value::Bool(value) => {
            if *value {
                "True".to_owned()
            } else {
                "False".to_owned()
            }
        }
        Value::Number(value) => value.to_string(),
        Value::String(value) => {
            let escaped = value.replace('\\', "\\\\").replace('\'', "\\'");
            format!("'{escaped}'")
        }
        Value::Array(values) => format!(
            "[{}]",
            values
                .iter()
                .map(python_repr)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::Object(values) => format!(
            "{{{}}}",
            values
                .iter()
                .map(|(key, value)| format!(
                    "{}: {}",
                    python_repr(&Value::String(key.clone())),
                    python_repr(value)
                ))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

fn usage(message: String) -> Outcome {
    Outcome::new(Verdict::Usage(message.clone()), Vec::new()).with_stderr(vec![message])
}

fn number(value: &Value) -> Option<f64> {
    num::finite(value, "").ok()
}

fn point(value: &Value) -> Option<Point> {
    let values = value.as_array()?;
    if values.len() != 3 {
        return None;
    }
    Some([
        number(&values[0])?,
        number(&values[1])?,
        number(&values[2])?,
    ])
}

fn parse_bores(path: &Path) -> Result<Vec<Bore>, Box<Outcome>> {
    let data = match fs::read_to_string(path) {
        Ok(data) => data,
        Err(error) => {
            let message = if error.kind() == std::io::ErrorKind::NotFound {
                format!(
                    "ERROR: cannot read bores file {}: [Errno 2] No such file or directory: '{}'",
                    path.display(),
                    path.display()
                )
            } else {
                format!("ERROR: cannot read bores file {}: {error}", path.display())
            };
            return Err(Box::new(usage(message)));
        }
    };
    let mut value: Value = match serde_json::from_str(&data) {
        Ok(value) => value,
        Err(error) => {
            let message = if data.trim().is_empty() {
                format!(
                    "ERROR: cannot read bores file {}: Expecting value: line 1 column 1 (char 0)",
                    path.display()
                )
            } else if error.to_string().starts_with("expected ident at ") {
                let line_start = data
                    .split_inclusive('\n')
                    .take(error.line().saturating_sub(1))
                    .map(str::len)
                    .sum::<usize>();
                let byte_offset = line_start
                    .saturating_add(error.column().saturating_sub(2))
                    .min(data.len());
                let prefix = &data[..byte_offset];
                let char_offset = prefix.chars().count();
                let column = prefix
                    .rsplit('\n')
                    .next()
                    .map_or(1, |line| line.chars().count() + 1);
                format!(
                    "ERROR: cannot read bores file {}: Expecting value: line {} column {} (char {})",
                    path.display(),
                    error.line(),
                    column,
                    char_offset
                )
            } else {
                format!(
                    "ERROR: cannot read bores file {}: {}",
                    path.display(),
                    error
                )
            };
            return Err(Box::new(usage(message)));
        }
    };
    if let Value::Object(map) = &value {
        value = map
            .get("bores")
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new()));
    }
    let entries = match value {
        Value::Array(entries) => entries,
        _ => {
            return Err(Box::new(usage(format!(
                "ERROR: {} must contain a JSON list of bore entries, or an object with a \"bores\" list.",
                path.display()
            ))));
        }
    };
    let mut bores = Vec::with_capacity(entries.len());
    for entry in entries {
        let fields = match &entry {
            Value::Object(fields) => fields,
            _ => {
                return Err(Box::new(usage(format!(
                    "ERROR: bore entry must be an object: {}",
                    python_repr(&entry)
                ))));
            }
        };
        let required = ["name", "part", "start", "end"];
        let missing: Vec<_> = required
            .iter()
            .filter(|field| !fields.contains_key(**field))
            .copied()
            .collect();
        if !missing.is_empty() {
            let fields = missing
                .iter()
                .map(|field| format!("'{field}'"))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(Box::new(usage(format!(
                "ERROR: bore entry missing [{fields}]: {}",
                python_repr(&entry)
            ))));
        }
        let start_value = &fields["start"];
        let end_value = &fields["end"];
        let (Some(start_values), Some(end_values)) = (start_value.as_array(), end_value.as_array())
        else {
            return Err(Box::new(usage(format!(
                "ERROR: bore '{}' start/end must be [x,y,z]: {}",
                python_string(&fields["name"]),
                python_repr(&entry)
            ))));
        };
        if start_values.len() != 3 || end_values.len() != 3 {
            return Err(Box::new(usage(format!(
                "ERROR: bore '{}' start/end must be [x,y,z]: {}",
                python_string(&fields["name"]),
                python_repr(&entry)
            ))));
        }
        let (Some(start), Some(end)) = (point(start_value), point(end_value)) else {
            return Err(Box::new(usage(format!(
                "ERROR: bore '{}' start/end must be [x,y,z]: {}",
                python_string(&fields["name"]),
                python_repr(&entry)
            ))));
        };
        let length = axis_direction(start, end).0;
        if !length.is_finite() || length <= 0.0 {
            return Err(Box::new(usage(format!(
                "ERROR: bore '{}' needs distinct finite start/end points",
                python_string(&fields["name"])
            ))));
        }
        let diameter = match fields.get("diameter") {
            None | Some(Value::Null) => None,
            Some(value) => match number(value) {
                Some(diameter) if diameter > 0.02 => Some(diameter),
                _ => {
                    return Err(Box::new(usage(format!(
                        "ERROR: bore '{}' diameter must be finite and above 0.02 mm",
                        python_string(&fields["name"])
                    ))));
                }
            },
        };
        let step_mm = match num::optional(fields.get("step_mm"), "step_mm")
            .and_then(|x| x.map(|x| num::positive(x, "step_mm")).transpose())
        {
            Ok(step) => step.unwrap_or(0.25),
            Err(e) => {
                return Err(Box::new(usage(format!(
                    "ERROR: bore '{}' {e}",
                    python_string(&fields["name"])
                ))));
            }
        };
        bores.push(Bore {
            name: fields["name"].clone(),
            part: python_string(&fields["part"]),
            start,
            end,
            step_mm,
            diameter,
        });
    }
    Ok(bores)
}

fn stl_part_name(path: &Path) -> String {
    path.file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_lowercase()
}

fn match_part<'a>(bores: &'a [Bore], stl_path: &Path) -> Vec<&'a Bore> {
    let base = stl_part_name(stl_path);
    bores
        .iter()
        .filter(|bore| bore.part.to_lowercase() == base)
        .collect()
}

#[allow(clippy::cast_possible_truncation)]
fn sample_axis(start: Point, end: Point, step_mm: f64) -> Vec<Point> {
    let delta = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
    let length = (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2]).sqrt();
    if length == 0.0 {
        return vec![start];
    }
    let count = ((length / step_mm) as usize + 1).max(2);
    let intervals = (count - 1) as f64;
    let increment = [
        delta[0] / intervals,
        delta[1] / intervals,
        delta[2] / intervals,
    ];
    (0..count)
        .map(|index| {
            if index + 1 == count {
                end
            } else {
                let index = index as f64;
                [
                    start[0] + increment[0] * index,
                    start[1] + increment[1] * index,
                    start[2] + increment[2] * index,
                ]
            }
        })
        .collect()
}

const SURFACE_TOLERANCE_MM: f64 = 1e-8;

fn strictly_inside(
    containment: &Containment,
    query: &QueryMesh,
    point: Point,
) -> Result<bool, String> {
    if !containment.contains(point) {
        return Ok(false);
    }
    let closest = query
        .closest_point(&QueryPose::identity(), point, false, None)
        .map_err(|error| error.to_string())?;
    let Some(closest) = closest else {
        return Ok(true);
    };
    let distance = (0..3)
        .map(|axis| (point[axis] - closest.point[axis]).powi(2))
        .sum::<f64>()
        .sqrt();
    Ok(distance > SURFACE_TOLERANCE_MM)
}

fn blocked_points(
    containment: &Containment,
    query: &QueryMesh,
    start: Point,
    end: Point,
    step_mm: f64,
) -> Result<(usize, usize, Option<Point>), String> {
    let samples = sample_axis(start, end, step_mm);
    let mut blocked = Vec::new();
    for point in samples.iter().copied() {
        if strictly_inside(containment, query, point)? {
            blocked.push(point);
        }
    }
    Ok((blocked.len(), samples.len(), blocked.first().copied()))
}

fn axis_direction(start: Point, end: Point) -> (f64, Point) {
    let delta = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
    let length = (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2]).sqrt();
    if length == 0.0 {
        (length, [0.0, 0.0, 1.0])
    } else {
        (
            length,
            [delta[0] / length, delta[1] / length, delta[2] / length],
        )
    }
}

fn first_ray_hit(
    query: &QueryMesh,
    origin: Point,
    direction: Point,
    length: f64,
) -> Result<Option<Point>, String> {
    let hit = query
        .cast_ray(&QueryPose::identity(), origin, direction, length)
        .map_err(|error| error.to_string())?;
    Ok(hit.filter(|hit| hit.distance < length).map(|hit| hit.point))
}

fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalize(vector: Point) -> Point {
    let length = (vector[0] * vector[0] + vector[1] * vector[1] + vector[2] * vector[2]).sqrt();
    [vector[0] / length, vector[1] / length, vector[2] / length]
}

fn radial_axes(direction: Point) -> (Point, Point) {
    let reference = if direction[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let a = normalize(cross(direction, reference));
    (a, cross(direction, a))
}

fn ring_origins(start: Point, direction: Point, radius: f64, count: usize) -> Vec<Point> {
    let (a, b) = radial_axes(direction);
    (0..count)
        .map(|index| {
            let angle = std::f64::consts::TAU * index as f64 / count as f64;
            [
                start[0] + radius * (angle.cos() * a[0] + angle.sin() * b[0]),
                start[1] + radius * (angle.cos() * a[1] + angle.sin() * b[1]),
                start[2] + radius * (angle.cos() * a[2] + angle.sin() * b[2]),
            ]
        })
        .collect()
}

fn ring_hits(
    query: &QueryMesh,
    start: Point,
    direction: Point,
    radius: f64,
    length: f64,
) -> Result<bool, String> {
    for origin in ring_origins(start, direction, radius, 16) {
        if first_ray_hit(query, origin, direction, length)?.is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}

const GAUGE_SECTIONS: usize = 96;
const GAUGE_OVERLAP_THRESHOLD_MM3: f64 = 1.0e-6;
const INFER_SECTIONS: usize = 72;
const INFER_PROBE_OFFSETS_MM: [f64; 3] = [0.05, 0.25, 0.5];
const INFER_AMBIGUITY_RATIO: f64 = 0.05;

#[allow(clippy::cast_possible_truncation)]
fn cylinder_gauge(start: Point, direction: Point, length: f64, radius: f64) -> Mesh {
    let (a, b) = radial_axes(direction);
    let mut vertices = Vec::with_capacity(GAUGE_SECTIONS * 2 + 2);
    for axial in [0.0, length] {
        for index in 0..GAUGE_SECTIONS {
            let angle = std::f64::consts::TAU * index as f64 / GAUGE_SECTIONS as f64;
            vertices.push(std::array::from_fn(|axis| {
                start[axis]
                    + direction[axis] * axial
                    + radius * (angle.cos() * a[axis] + angle.sin() * b[axis])
            }));
        }
    }
    let bottom_center = vertices.len() as u32;
    vertices.push(start);
    let top_center = vertices.len() as u32;
    vertices.push(std::array::from_fn(|axis| {
        start[axis] + direction[axis] * length
    }));
    let mut faces = Vec::with_capacity(GAUGE_SECTIONS * 4);
    for index in 0..GAUGE_SECTIONS {
        let next = (index + 1) % GAUGE_SECTIONS;
        let i = index as u32;
        let n = next as u32;
        let top_i = i + GAUGE_SECTIONS as u32;
        let top_next = n + GAUGE_SECTIONS as u32;
        faces.extend([
            [i, n, top_next],
            [i, top_next, top_i],
            [bottom_center, n, i],
            [top_center, top_i, top_next],
        ]);
    }
    Mesh { vertices, faces }
}

fn faceted_bore_profile(
    mesh: &Mesh,
    start: Point,
    end: Point,
    diameter: f64,
) -> Option<Vec<Point>> {
    let (_, direction) = axis_direction(start, end);
    let (a, b) = radial_axes(direction);
    let radius = diameter / 2.0;
    let tolerance = 1.0e-5_f64.max(radius * 1.0e-5);
    for fraction in [0.5, 0.25, 0.75] {
        let centre = std::array::from_fn(|axis| start[axis] + fraction * (end[axis] - start[axis]));
        let Some(section) = mesh.section(centre, direction) else {
            continue;
        };
        for loop_points in section.closed {
            let mut vertices: Vec<_> = loop_points
                .iter()
                .map(|point| {
                    let relative =
                        std::array::from_fn::<_, 3, _>(|axis| point[axis] - centre[axis]);
                    [dot(relative, a), dot(relative, b)]
                })
                .collect();
            if vertices.first() == vertices.last() {
                vertices.pop();
            }
            // A triangulated cylindrical wall introduces collinear section
            // points at its face diagonals. Collapse those before checking
            // that the remaining vertices form the nominal regular loop.
            loop {
                if vertices.len() < 3 {
                    break;
                }
                let keep: Vec<_> = (0..vertices.len())
                    .filter_map(|index| {
                        let previous = vertices[(index + vertices.len() - 1) % vertices.len()];
                        let current = vertices[index];
                        let next = vertices[(index + 1) % vertices.len()];
                        let chord = [next[0] - previous[0], next[1] - previous[1]];
                        let offset = [current[0] - previous[0], current[1] - previous[1]];
                        let chord_length = chord[0].hypot(chord[1]);
                        (chord_length == 0.0
                            || (chord[0] * offset[1] - chord[1] * offset[0]).abs() / chord_length
                                > tolerance)
                            .then_some(current)
                    })
                    .collect();
                if keep.len() == vertices.len() {
                    break;
                }
                vertices = keep;
            }
            if vertices.len() < 16
                || vertices
                    .iter()
                    .any(|point| (point[0].hypot(point[1]) - radius).abs() > tolerance)
            {
                continue;
            }
            let mut angles: Vec<_> = vertices
                .iter()
                .map(|point| point[1].atan2(point[0]))
                .collect();
            angles.sort_by(f64::total_cmp);
            let equal_gap = std::f64::consts::TAU / angles.len() as f64;
            if (0..angles.len()).all(|index| {
                let next = if index + 1 == angles.len() {
                    angles[0] + std::f64::consts::TAU
                } else {
                    angles[index + 1]
                };
                (next - angles[index] - equal_gap).abs() <= tolerance / radius
            }) {
                vertices.sort_by(|left, right| {
                    left[1].atan2(left[0]).total_cmp(&right[1].atan2(right[0]))
                });
                return Some(
                    vertices
                        .iter()
                        .map(|point| {
                            [
                                a[0] * point[0] + b[0] * point[1],
                                a[1] * point[0] + b[1] * point[1],
                                a[2] * point[0] + b[2] * point[1],
                            ]
                        })
                        .collect(),
                );
            }
        }
    }
    None
}

fn dot(a: Point, b: Point) -> f64 {
    (0..3).map(|axis| a[axis] * b[axis]).sum()
}

// Numeric values are bounded by the validated geometry and sampling limits in this routine.
#[allow(clippy::cast_possible_truncation)]
fn faceted_gauge(
    start: Point,
    direction: Point,
    length: f64,
    profile: &[Point],
    allowance: f64,
) -> Mesh {
    let profile_radius = profile
        .first()
        .map_or(0.0, |point| dot(*point, *point).sqrt());
    let inset = 1.0 - allowance / profile_radius;
    let count = profile.len();
    let mut vertices = Vec::with_capacity(count * 2);
    for axial in [0.0, length] {
        for point in profile {
            vertices.push(std::array::from_fn(|axis| {
                start[axis] + direction[axis] * axial + point[axis] * inset
            }));
        }
    }
    let mut faces = Vec::with_capacity(count * 4);
    for index in 0..count {
        let next = (index + 1) % count;
        let i = index as u32;
        let j = next as u32;
        let top_i = i + count as u32;
        let top_j = j + count as u32;
        faces.extend([[i, j, top_j], [i, top_j, top_i]]);
    }
    for index in 1..count - 1 {
        let i = index as u32;
        let j = (index + 1) as u32;
        let top = count as u32;
        faces.extend([[0, j, i], [top, top + i, top + j]]);
    }
    Mesh { vertices, faces }
}

/// Intersect the actual clearance cylinder with the solid. Backend errors
/// must not become a pass: callers surface them as gauge inconclusive (code 5).
pub(crate) fn wall_intrudes(
    mesh: &Mesh,
    start: Point,
    direction: Point,
    length: f64,
    radius: f64,
) -> Result<bool, String> {
    gauge_intrusion_volume(mesh, start, direction, length, radius).map(|volume| volume.is_some())
}

pub(crate) fn gauge_intrusion_volume(
    mesh: &Mesh,
    start: Point,
    direction: Point,
    length: f64,
    radius: f64,
) -> Result<Option<f64>, String> {
    gauge_intrusion_volume_with_profile(mesh, start, direction, length, radius, None)
}

fn gauge_intrusion_volume_with_profile(
    mesh: &Mesh,
    start: Point,
    direction: Point,
    length: f64,
    radius: f64,
    profile: Option<&[Point]>,
) -> Result<Option<f64>, String> {
    gauge_intrusion_volume_prepared(mesh, None, start, direction, length, radius, profile)
}

fn gauge_intrusion_volume_prepared(
    mesh: &Mesh,
    prepared: Option<&scad_mesh::boolean::PreparedSolid>,
    start: Point,
    direction: Point,
    length: f64,
    radius: f64,
    profile: Option<&[Point]>,
) -> Result<Option<f64>, String> {
    if !length.is_finite()
        || length <= 0.0
        || !radius.is_finite()
        || radius <= 0.0
        || !direction.iter().all(|value| value.is_finite())
    {
        return Err("invalid cylinder gauge dimensions or direction".into());
    }
    let direction = normalize(direction);
    let gauge = profile.map_or_else(
        || cylinder_gauge(start, direction, length, radius),
        |profile| faceted_gauge(start, direction, length, profile, 0.01),
    );
    let own_prepared;
    let prepared = if let Some(prepared) = prepared {
        prepared
    } else {
        own_prepared = boolean::PreparedSolid::new(mesh).map_err(|error| error.to_string())?;
        &own_prepared
    };
    let gauge_prepared = boolean::PreparedSolid::new(&gauge).map_err(|error| error.to_string())?;
    let overlap = boolean::intersection_prepared(prepared, &gauge_prepared)
        .map_err(|error| error.to_string())?;
    let volume = overlap.metrics().volume.abs();
    if !volume.is_finite() {
        return Err("non-finite 3D gauge overlap volume".into());
    }
    Ok((volume > GAUGE_OVERLAP_THRESHOLD_MM3).then_some(volume))
}

fn infer_seat_diameter(
    query: &QueryMesh,
    containment: &Containment,
    axis_points: &[Point],
    direction: Point,
    max_distance: f64,
) -> Result<Option<f64>, String> {
    let unit_directions = ring_origins([0.0; 3], direction, 1.0, INFER_SECTIONS);
    // The requested seat can itself be obstructed. A radial cast from a point
    // inside that obstruction measures the obstruction's boundary and can
    // invent a smaller bore. Find the nearest seat-side point that is still in
    // the void, then infer from its surrounding wall.
    let measure = |point: Point| -> Result<Option<f64>, String> {
        let mut distances = Vec::with_capacity(INFER_SECTIONS);
        for radial in &unit_directions {
            let Some(hit) = query
                .cast_ray(&QueryPose::identity(), point, *radial, max_distance)
                .map_err(|error| error.to_string())?
            else {
                return Ok(None);
            };
            distances.push(hit.distance);
        }
        // A localized rib at the seat may shorten a few rays. The median
        // estimates the enclosing circular wall without letting that
        // angular outlier redefine the undeclared bore diameter.
        distances.sort_by(f64::total_cmp);
        let mid = distances.len() / 2;
        let median = (distances[mid - 1] + distances[mid]) / 2.0;
        let inradius = median * (std::f64::consts::PI / INFER_SECTIONS as f64).cos();
        Ok(Some(2.0 * inradius))
    };
    let start = axis_points[0];
    for point in axis_points
        .iter()
        .rev()
        .copied()
        .filter(|point| !containment.contains(*point))
    {
        // An end exactly on a seat floor lies on the step into a narrower
        // hole, so rays there graze the smaller wall. Measure just back from
        // the end and a little further, and refuse to guess if they disagree.
        let available = (0..3)
            .map(|axis| (point[axis] - start[axis]).powi(2))
            .sum::<f64>()
            .sqrt();
        let mut diameters = Vec::new();
        for offset in INFER_PROBE_OFFSETS_MM {
            let offset = offset.min(available);
            let probe = std::array::from_fn(|axis| point[axis] - direction[axis] * offset);
            if containment.contains(probe) {
                continue;
            }
            if let Some(diameter) = measure(probe)? {
                diameters.push(diameter);
            }
        }
        let (Some(low), Some(high)) = (
            diameters.iter().copied().reduce(f64::min),
            diameters.iter().copied().reduce(f64::max),
        ) else {
            continue;
        };
        if high - low > INFER_AMBIGUITY_RATIO * high {
            return Err(format!(
                "the hole wall changes from {low:.2} to {high:.2} mm within {} mm of the seat end (the end sits on a step), so the seat size is ambiguous -- declare \"diameter\" for this bore",
                INFER_PROBE_OFFSETS_MM[INFER_PROBE_OFFSETS_MM.len() - 1]
            ));
        }
        return Ok(Some(high));
    }
    Ok(None)
}

fn python_g(value: f64) -> String {
    let mut formatted = format!("{value:.6}");
    while formatted.contains('.') && formatted.ends_with('0') {
        formatted.pop();
    }
    if formatted.ends_with('.') {
        formatted.pop();
    }
    formatted
}

pub fn run(bores_path: &Path, stls: &[PathBuf]) -> Outcome {
    run_with_assets(bores_path, stls, None)
}

pub(crate) fn run_with_assets(
    bores_path: &Path,
    stls: &[PathBuf],
    assets: Option<&crate::mesh_assets::MeshAssets>,
) -> Outcome {
    if stls.is_empty() {
        return usage("Need at least 1 STL file to check.".to_owned());
    }
    let bores = match parse_bores(bores_path) {
        Ok(bores) => bores,
        Err(outcome) => return *outcome,
    };
    if bores.is_empty() {
        return usage(format!(
            "ERROR: {} declares no bores.",
            bores_path.display()
        ));
    }

    let mut failures = Vec::new();
    let mut notes = Vec::new();
    let mut checked = 0;
    let mut matched_names = HashSet::new();
    for stl_path in stls {
        let entries = match_part(&bores, stl_path);
        if entries.is_empty() {
            continue;
        }
        let decoded;
        let mesh = if let Some(mesh) = assets.and_then(|assets| assets.get(stl_path)) {
            mesh
        } else {
            decoded = match scad_mesh::load(stl_path) {
                Ok(mesh) => mesh,
                Err(error) => {
                    return usage(format!(
                        "ERROR: cannot load {}: {error}",
                        stl_path.display()
                    ));
                }
            };
            &decoded
        };
        if mesh.faces.is_empty() {
            return usage(format!(
                "ERROR: {} contains no geometry.",
                stl_path.display()
            ));
        }
        if !mesh.topology().is_watertight {
            return usage(format!(
                "ERROR: {} is not watertight -- containment results for it are unreliable.",
                stl_path.display()
            ));
        }
        let Some(containment) = Containment::new(mesh) else {
            return usage(format!(
                "ERROR: {} contains no geometry.",
                stl_path.display()
            ));
        };
        let query = match assets.map_or_else(
            || QueryMesh::new(mesh).map(std::rc::Rc::new),
            |assets| assets.query(stl_path, mesh),
        ) {
            Ok(query) => query,
            Err(error) => {
                return usage(format!(
                    "ERROR: cannot query mesh {}: {error}",
                    stl_path.display()
                ));
            }
        };
        let prepared = assets
            .and_then(|assets| assets.prepared(stl_path, mesh).ok())
            .or_else(|| boolean::PreparedSolid::new(mesh).ok().map(std::rc::Rc::new));
        for bore in entries {
            let name = python_string(&bore.name);
            matched_names.insert(name.clone());
            let (mut blocked, total, mut first) =
                match blocked_points(&containment, &query, bore.start, bore.end, bore.step_mm) {
                    Ok(result) => result,
                    Err(error) => {
                        return usage(format!(
                            "ERROR: cannot query mesh {}: {error}",
                            stl_path.display()
                        ));
                    }
                };
            checked += 1;
            let (length, direction) = axis_direction(bore.start, bore.end);
            if blocked == 0 && length > 0.0 {
                first = match first_ray_hit(&query, bore.start, direction, length) {
                    Ok(point) => point,
                    Err(error) => {
                        return usage(format!(
                            "ERROR: cannot query mesh {}: {error}",
                            stl_path.display()
                        ));
                    }
                };
                if first.is_some() {
                    blocked = 1;
                }
            }
            let inferred_diameter = if bore.diameter.is_none() && length > 0.0 {
                let diagonal = mesh.metrics().bounds.map_or(1.0, |[lo, hi]| {
                    (0..3)
                        .map(|axis| (hi[axis] - lo[axis]).powi(2))
                        .sum::<f64>()
                        .sqrt()
                });
                match infer_seat_diameter(
                    &query,
                    &containment,
                    &sample_axis(bore.start, bore.end, bore.step_mm),
                    direction,
                    diagonal * 2.0 + 1.0,
                ) {
                    Ok(Some(diameter)) => {
                        notes.push(format!("NOTE: '{name}' has no \"diameter\" -- inferred {diameter:.2} mm from the hole wall at the seat and checked that width along the path; declare \"diameter\" for the size the part really needs"));
                        Some(diameter)
                    }
                    Ok(None) => {
                        failures.push(format!("UNDECLARED: '{name}' in {} has no \"diameter\" and no closed hole wall was found near its seat to infer one -- only a centreline would be checked, and a pinhole passes that", stl_path.file_name().and_then(|value| value.to_str()).unwrap_or_default()));
                        continue;
                    }
                    Err(error) => {
                        return Outcome::new(
                            Verdict::Inconclusive("gauge".into()),
                            vec![format!(
                                "INCONCLUSIVE: could not infer seat diameter for '{name}': {error}"
                            )],
                        );
                    }
                }
            } else {
                None
            };
            if blocked == 0 && length > 0.0 {
                let diameter = bore.diameter.or(inferred_diameter);
                if let Some(diameter) = diameter {
                    let radius = diameter / 2.0;
                    let profile = bore
                        .diameter
                        .and_then(|_| faceted_bore_profile(mesh, bore.start, bore.end, diameter));
                    match ring_hits(&query, bore.start, direction, radius - 0.01, length) {
                        Ok(true) if profile.is_none() => {
                            let kind = if bore.diameter.is_some() {
                                "declared"
                            } else {
                                "seat (inferred)"
                            };
                            failures.push(format!(
                            "BLOCKED: '{name}' in {} -- narrower than the {kind} diameter {}: a ray at radius {} mm from the axis hits material before the seat",
                            stl_path.file_name().and_then(|value| value.to_str()).unwrap_or_default(),
                            python_g(diameter),
                            python_g(radius)
                        ));
                            continue;
                        }
                        Ok(_) => {
                            let mut intrusion = match gauge_intrusion_volume_prepared(
                                mesh,
                                prepared.as_deref(),
                                bore.start,
                                direction,
                                length,
                                radius - 0.01,
                                profile.as_deref(),
                            ) {
                                Ok(volume) => volume,
                                Err(error) => {
                                    return Outcome::new(
                                        Verdict::Inconclusive("gauge".into()),
                                        vec![format!(
                                            "INCONCLUSIVE: could not measure the 3D gauge for '{name}': {error}"
                                        )],
                                    );
                                }
                            };
                            if intrusion.is_some() && profile.is_none() && bore.diameter.is_some() {
                                let matching_profile =
                                    faceted_bore_profile(mesh, bore.start, bore.end, diameter);
                                if let Some(profile) = matching_profile {
                                    intrusion = match gauge_intrusion_volume_prepared(
                                        mesh,
                                        prepared.as_deref(),
                                        bore.start,
                                        direction,
                                        length,
                                        radius - 0.01,
                                        Some(&profile),
                                    ) {
                                        Ok(volume) => volume,
                                        Err(error) => {
                                            return Outcome::new(
                                                Verdict::Inconclusive("gauge".into()),
                                                vec![format!(
                                                    "INCONCLUSIVE: could not measure the 3D gauge for '{name}': {error}"
                                                )],
                                            );
                                        }
                                    };
                                }
                            }
                            if let Some(volume) = intrusion {
                                failures.push(format!(
                                "BLOCKED: '{name}' in {} -- 3D gauge of {} diameter {} mm intersects {} mm^3 of material between the probe rays (required: 0 mm^3)",
                                stl_path.file_name().and_then(|value| value.to_str()).unwrap_or_default(),
                                if bore.diameter.is_some() { "declared" } else { "inferred seat" },
                                python_g(diameter),
                                crate::scad_render::significant(volume, 6)
                            ));
                                continue;
                            }
                        }
                        Err(error) => {
                            return usage(format!(
                                "ERROR: cannot query mesh {}: {error}",
                                stl_path.display()
                            ));
                        }
                    }
                }
            }
            if let Some(first) = first {
                failures.push(format!(
                    "BLOCKED: '{name}' in {} -- {blocked}/{total} sampled points along the bore axis are inside solid material (about {:.1} mm of the {length:.1} mm path; required: 0 mm), first at ({:.2}, {:.2}, {:.2})",
                    stl_path.file_name().and_then(|value| value.to_str()).unwrap_or_default(),
                    length * blocked as f64 / total.max(1) as f64,
                    first[0], first[1], first[2]
                ));
            }
        }
    }

    let unmatched: Vec<_> = bores
        .iter()
        .map(|bore| python_string(&bore.name))
        .filter(|name| !matched_names.contains(name))
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    if !unmatched.is_empty() {
        let mut unmatched = unmatched;
        unmatched.sort();
        return usage(format!(
            "ERROR: no input STL matched these declared bores' \"part\": [{}]",
            unmatched
                .iter()
                .map(|name| format!("'{name}'"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if !failures.is_empty() {
        let mut lines = notes;
        lines.push("FAIL:".to_owned());
        lines.extend(
            failures
                .into_iter()
                .map(|failure| {
                    let hint = if failure.starts_with("UNDECLARED:") {
                        "add \"diameter\" (the size of what goes in) to this entry in bores.json"
                    } else {
                        "extend the bore/pocket geometry in the part's .scad so material is removed along the whole declared path (or correct the bore's start/end in bores.json)"
                    };
                    format!("  - {failure} -- Hint: {hint}")
                }),
        );
        lines.push(
            "Fix at the source -- extend the bore/pocket geometry so material is actually removed along the whole declared path. Do not shorten the declared 'end' just to make this pass; 'end' is the real seat position the bearing/shaft/fastener needs to reach.".to_owned(),
        );
        return Outcome::new(Verdict::Fail, lines);
    }
    notes.push(format!(
        "OK: {checked} declared bore(s) clear along their full path."
    ));
    Outcome::new(
        scad_core::Checked::new(checked).map_or(Verdict::Done, Verdict::Passed),
        notes,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs::File,
        sync::atomic::{AtomicUsize, Ordering},
    };

    static TEST_FILE_ID: AtomicUsize = AtomicUsize::new(0);

    #[test]
    fn geometry_helpers_pin_axis_sampling_and_python_repr() {
        assert_eq!(
            python_repr(&serde_json::json!(["a'b", true, null])),
            "['a\\'b', True, None]"
        );
        assert_eq!(
            sample_axis([1.0, 2.0, 3.0], [1.0, 2.0, 5.0], 1.0),
            vec![[1.0, 2.0, 3.0], [1.0, 2.0, 4.0], [1.0, 2.0, 5.0]]
        );
        let (length, direction) = axis_direction([0.0, 0.0, 0.0], [2.0, 3.0, 6.0]);
        assert!((length - 7.0).abs() < 1e-12);
        assert_eq!(direction, [2.0 / 7.0, 3.0 / 7.0, 6.0 / 7.0]);
        let (a, b) = radial_axes([0.9, (1.0_f64 - 0.9 * 0.9).sqrt(), 0.0]);
        assert!((dot(a, b)).abs() < 1e-12);
        assert!((dot(a, a).sqrt() - 1.0).abs() < 1e-12);
        assert!(a[2] > 0.0, "the threshold case uses the y reference axis");
    }

    #[test]
    fn sample_axis_uses_three_dimensional_euclidean_length() {
        assert_eq!(
            sample_axis([0.0; 3], [3.0, 4.0, 0.0], 2.0),
            vec![[0.0, 0.0, 0.0], [1.5, 2.0, 0.0], [3.0, 4.0, 0.0]]
        );
    }

    #[test]
    fn parse_bores_rejects_nonpositive_and_tiny_diameters() {
        for diameter in [0.0, 0.02] {
            let raw = serde_json::json!([{"name":"x","part":"p","start":[0,0,0],"end":[0,0,1],"diameter":diameter}]).to_string();
            let path = std::env::temp_dir().join(format!(
                "bore-invalid-{}-{}.json",
                std::process::id(),
                TEST_FILE_ID.fetch_add(1, Ordering::Relaxed)
            ));
            fs::write(&path, raw).unwrap();
            let result = parse_bores(&path);
            let _ = fs::remove_file(path);
            assert!(result.is_err(), "diameter {diameter} accepted");
        }
    }

    fn box_mesh(lo: Point, hi: Point) -> Mesh {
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
        let faces = vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [3, 7, 6],
            [3, 6, 2],
            [0, 4, 7],
            [0, 7, 3],
            [1, 2, 6],
            [1, 6, 5],
        ];
        Mesh { vertices, faces }
    }

    // Numeric values are bounded by the validated geometry and sampling limits in this routine.
    #[allow(clippy::cast_possible_truncation)]
    fn faceted_bore_plate() -> Mesh {
        // A 32-sided, nominal 5 mm through bore in a square plate. The small
        // gap between this inscribed polygon and the circular gauge is the
        // false obstruction reported by the Python checker (0.0196 mm^3).
        let sides = 32usize;
        let mut vertices = Vec::with_capacity(sides * 4);
        for z in [0.0, 5.0] {
            for radius in [2.5, 5.0] {
                for i in 0..sides {
                    let angle = std::f64::consts::TAU * i as f64 / sides as f64;
                    vertices.push([radius * angle.cos(), radius * angle.sin(), z]);
                }
            }
        }
        let mut faces = Vec::with_capacity(sides * 8);
        for i in 0..sides {
            let j = (i + 1) % sides;
            let (bi, bj, boi, boj) = (i as u32, j as u32, (sides + i) as u32, (sides + j) as u32);
            let (ti, tj, toi, toj) = (
                bi + 2 * sides as u32,
                bj + 2 * sides as u32,
                boi + 2 * sides as u32,
                boj + 2 * sides as u32,
            );
            // top and bottom annular caps, outer wall, and bore wall
            faces.extend([
                [bi, bj, boj],
                [bi, boj, boi],
                [ti, toi, toj],
                [ti, toj, tj],
                [boi, boj, toj],
                [boi, toj, toi],
                [bi, ti, tj],
                [bi, tj, bj],
            ]);
        }
        Mesh { vertices, faces }
    }

    fn run_mesh_check(mesh: &Mesh) -> Outcome {
        let id = TEST_FILE_ID.fetch_add(1, Ordering::Relaxed);
        let stem =
            std::env::temp_dir().join(format!("bore-reachability-{}-{id}", std::process::id()));
        let stl = stem.with_extension("stl");
        let bores = stem.with_extension("json");
        let mut file = File::create(&stl).expect("create temporary STL");
        scad_mesh::write_stl(&mut file, mesh).expect("write temporary STL");
        let entry = serde_json::json!([
            {
                "name": "D5",
                "part": stl.file_stem().unwrap().to_string_lossy(),
                "start": [0, 0, -0.95],
                "end": [0, 0, 5.95],
                "diameter": 5
            },
            {
                "name": "D5-copy",
                "part": stl.file_stem().unwrap().to_string_lossy(),
                "start": [0, 0, -0.95],
                "end": [0, 0, 5.95],
                "diameter": 5
            }
        ]);
        fs::write(&bores, entry.to_string()).expect("write temporary bores file");
        let result = run(&bores, std::slice::from_ref(&stl));
        let _ = fs::remove_file(stl);
        let _ = fs::remove_file(bores);
        result
    }

    #[test]
    fn nominal_faceted_bore_has_no_gauge_intrusion() {
        let plate = faceted_bore_plate();
        let result = run_mesh_check(&plate);
        assert!(result.verdict.is_pass(), "{result:?}");
        assert_eq!(
            result.verdict,
            Verdict::Passed(scad_core::Checked::new(2).unwrap())
        );
    }

    #[test]
    fn faceted_gauge_still_detects_a_03_mm_ridge() {
        let profile: Vec<_> = (0..32)
            .map(|index| {
                let angle = std::f64::consts::TAU * index as f64 / 32.0;
                [2.5 * angle.cos(), 2.5 * angle.sin(), 0.0]
            })
            .collect();
        let ridge = box_mesh([2.2, -0.15, 1.0], [2.5, 0.15, 1.4]);
        let overlap = gauge_intrusion_volume_with_profile(
            &ridge,
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            5.0,
            2.49,
            Some(&profile),
        )
        .expect("Manifold gauge intersection");
        assert!(
            overlap.is_some(),
            "0.3 mm ridge was hidden by bore facet allowance"
        );
    }

    #[test]
    fn faceted_profile_is_centered_and_preserves_a_tilted_axis() {
        let mesh = faceted_bore_plate();
        let profile = faceted_bore_profile(&mesh, [0.0, 0.0, 0.0], [0.0, 0.0, 5.0], 5.0).unwrap();
        assert!(profile.iter().all(|p| p[0].is_finite() && p[1].is_finite()));
        let mut tilted_mesh = mesh.clone();
        for point in &mut tilted_mesh.vertices {
            let [x, y, z] = *point;
            *point = [z, y, -x];
        }
        let tilted =
            faceted_bore_profile(&tilted_mesh, [0.0, 0.0, 0.0], [5.0, 0.0, 0.0], 5.0).unwrap();
        assert!(tilted.iter().all(|p| p[0].is_finite() && p[1].is_finite()));
        assert!(
            profile
                .iter()
                .any(|p| (p[0].hypot(p[1]) - 2.5).abs() < 0.02)
        );
    }

    #[test]
    fn faceted_profile_is_translation_invariant_for_diagonal_axis() {
        let mesh = faceted_bore_plate();
        let offset = [7.0, -3.0, 5.0];
        let mut shifted = mesh.clone();
        for point in &mut shifted.vertices {
            *point = [
                point[0] + offset[0],
                point[1] + offset[1],
                point[2] + offset[2],
            ];
        }
        let original = faceted_bore_profile(&mesh, [0.0; 3], [0.0, 0.0, 5.0], 5.0).unwrap();
        let moved = faceted_bore_profile(
            &shifted,
            offset,
            [offset[0], offset[1], offset[2] + 5.0],
            5.0,
        )
        .unwrap();
        assert_eq!(original.len(), moved.len());
        for (a, b) in original.iter().zip(&moved) {
            for axis in 0..3 {
                assert!((a[axis] - b[axis]).abs() < 1e-12);
            }
        }
    }

    #[test]
    fn ray_hit_at_the_endpoint_is_outside_the_open_segment() {
        let query = QueryMesh::new(&box_mesh([0.0; 3], [1.0; 3])).unwrap();
        assert_eq!(
            first_ray_hit(&query, [-1.0, 0.5, 0.5], [1.0, 0.0, 0.0], 1.0).unwrap(),
            None
        );
    }

    #[test]
    // Numeric values are bounded by the validated geometry and sampling limits in this routine.
    #[allow(clippy::cast_possible_truncation)]
    fn mid_depth_plug_in_faceted_bore_still_fails() {
        let mut mesh = faceted_bore_plate();
        let plug = box_mesh([-0.15, -0.15, 2.0], [0.15, 0.15, 3.0]);
        let offset = mesh.vertices.len() as u32;
        mesh.vertices.extend(plug.vertices);
        mesh.faces.extend(
            plug.faces
                .into_iter()
                .map(|face| face.map(|index| index + offset)),
        );
        let result = run_mesh_check(&mesh);
        assert!(matches!(result.verdict, Verdict::Fail), "{result:?}");
    }

    #[test]
    // Numeric values are bounded by the validated geometry and sampling limits in this routine.
    #[allow(clippy::cast_possible_truncation)]
    fn blind_faceted_bore_still_fails() {
        let mut mesh = faceted_bore_plate();
        // Close the far end of the opening with a solid cap, leaving a blind bore.
        let cap = box_mesh([-3.0, -3.0, 4.0], [3.0, 3.0, 5.0]);
        let offset = mesh.vertices.len() as u32;
        mesh.vertices.extend(cap.vertices);
        mesh.faces.extend(
            cap.faces
                .into_iter()
                .map(|face| face.map(|index| index + offset)),
        );
        let result = run_mesh_check(&mesh);
        assert!(matches!(result.verdict, Verdict::Fail), "{result:?}");
    }

    #[test]
    fn eccentric_faceted_bore_still_fails() {
        let mut mesh = faceted_bore_plate();
        for index in (0..32).chain(64..96) {
            mesh.vertices[index][0] += 0.2;
        }
        let result = run_mesh_check(&mesh);
        assert!(matches!(result.verdict, Verdict::Fail), "{result:?}");
    }

    #[test]
    fn bore_reachability_missing_stls_returns_usage() {
        let result = run(Path::new("bores.json"), &[]);
        assert!(matches!(result.verdict, Verdict::Usage(_)));
    }

    #[test]
    fn bore_reachability_samples_zero_length_once() {
        assert_eq!(
            sample_axis([1.0, 2.0, 3.0], [1.0, 2.0, 3.0], 0.25),
            vec![[1.0, 2.0, 3.0]]
        );
    }

    #[test]
    fn unavailable_boolean_backend_is_a_gauge_inconclusive() {
        let result = wall_intrudes(&Mesh::default(), [0.0; 3], [0.0, 0.0, 1.0], 1.0, 0.5);
        assert!(result.is_err());
        assert_eq!(EXIT_MAP.code_for(&Verdict::Inconclusive("gauge".into())), 5);
    }

    #[test]
    fn oriented_96_section_gauge_detects_off_axis_intrusion_and_clears_open_space() {
        let obstruction = box_mesh([4.0, -0.1, -0.1], [6.0, 0.1, 0.1]);
        let clear = box_mesh([4.0, 1.0, -0.1], [6.0, 2.0, 0.1]);
        assert!(
            wall_intrudes(&obstruction, [0.0; 3], [1.0, 0.0, 0.0], 10.0, 0.49)
                .expect("Manifold gauge intersection")
        );
        assert!(
            !wall_intrudes(&clear, [0.0; 3], [1.0, 0.0, 0.0], 10.0, 0.49)
                .expect("Manifold empty intersection")
        );
        let gauge = cylinder_gauge([0.0; 3], [0.0, 0.0, 1.0], 2.0, 1.0);
        assert_eq!(gauge.faces.len(), GAUGE_SECTIONS * 4);
        assert!(gauge.topology().is_watertight);
    }

    #[test]
    fn seat_diameter_inference_does_not_treat_solid_material_as_a_bore() {
        let bore = box_mesh([-2.0, -2.0, -1.0], [2.0, 2.0, 1.0]);
        let query = QueryMesh::new(&bore).expect("closed box query");
        let containment = Containment::new(&bore).expect("closed box containment");
        let points = vec![[0.0, 0.0, -2.0], [0.0, 0.0, 0.0]];
        let inferred = infer_seat_diameter(&query, &containment, &points, [0.0, 0.0, 1.0], 10.0)
            .expect("radial ray queries");
        assert_eq!(inferred, None);
    }

    #[test]
    fn sample_axis_counts_steps_from_the_full_euclidean_length() {
        // 5 mm at 1 mm steps is 6 points; a length that dropped a squared term would give fewer
        assert_eq!(sample_axis([0.0; 3], [3.0, 4.0, 0.0], 1.0).len(), 6);
        assert_eq!(sample_axis([0.0; 3], [0.0, 3.0, 4.0], 1.0).len(), 6);
    }

    #[test]
    #[allow(clippy::cast_possible_truncation)]
    fn seat_diameter_inference_returns_the_inscribed_diameter_of_the_wall() {
        // a 10 mm round bore (720 facets) through a tube, z -1..1
        let n = 720;
        let profile = [(8.0, -1.0), (8.0, 1.0), (5.0, 1.0), (5.0, -1.0)];
        let mut vertices = Vec::new();
        for &(radius, z) in &profile {
            for index in 0..n {
                let angle = std::f64::consts::TAU * index as f64 / n as f64;
                vertices.push([radius * angle.cos(), radius * angle.sin(), z]);
            }
        }
        let mut faces = Vec::new();
        for ring in 0..profile.len() {
            let next_ring = (ring + 1) % profile.len();
            for index in 0..n {
                let next = (index + 1) % n;
                let [a, b, c, d] = [
                    ring * n + index,
                    ring * n + next,
                    next_ring * n + index,
                    next_ring * n + next,
                ]
                .map(|i| i as u32);
                faces.extend([[a, b, d], [a, d, c]]);
            }
        }
        let tube = Mesh { vertices, faces };
        let query = QueryMesh::new(&tube).expect("tube query");
        let containment = Containment::new(&tube).expect("tube containment");
        let inferred = infer_seat_diameter(
            &query,
            &containment,
            &[[0.0, 0.0, -0.5], [0.0, 0.0, 0.0]],
            [0.0, 0.0, 1.0],
            20.0,
        )
        .expect("radial ray queries")
        .expect("a wall around the axis");
        let want = 10.0 * (std::f64::consts::PI / INFER_SECTIONS as f64).cos();
        assert!((inferred - want).abs() < 1e-3, "{inferred} vs {want}");
    }
}
