use scad_mesh::{
    Mesh, Point,
    query::{QueryMesh, QueryPose},
};
use serde_json::Value;
use std::path::Path;

fn positive(spec: &Value, key: &str, default: Option<f64>) -> Result<f64, String> {
    let value = match spec.get(key) {
        Some(value) => value
            .as_f64()
            .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
            .ok_or_else(|| format!("{key} is not a number"))?,
        None => default.ok_or_else(|| format!("{key} is required"))?,
    };
    if !value.is_finite() || value <= 0.0 {
        return Err(format!("{key} must be finite and > 0"));
    }
    Ok(value)
}

fn delta(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}

pub(super) fn dot(a: Point, b: Point) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}

pub(super) fn norm(point: Point) -> f64 {
    dot(point, point).sqrt()
}

pub(super) fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn direction(value: &Value) -> Result<Point, String> {
    let invalid = || format!("direction {value} is not a non-zero [x, y, z]");
    let array = value
        .as_array()
        .filter(|a| a.len() == 3)
        .ok_or_else(invalid)?;
    let mut point = [0.0; 3];
    for (i, item) in array.iter().enumerate() {
        point[i] = item.as_f64().ok_or_else(invalid)?;
    }
    let length = norm(point);
    if !length.is_finite() || length == 0.0 {
        return Err(invalid());
    }
    Ok(point.map(|x| x / length))
}

fn stock_face(vertices: &[Point; 3], bounds: [Point; 2]) -> bool {
    (0..3).any(|axis| {
        bounds.iter().any(|side| {
            vertices
                .iter()
                .all(|point| (point[axis] - side[axis]).abs() <= 1e-6)
        })
    })
}

fn covers(views: &[Vec<bool>], target: &[bool], covered: &[bool], left: usize) -> bool {
    if target
        .iter()
        .zip(covered)
        .all(|(&needed, &seen)| !needed || seen)
    {
        return true;
    }
    if left == 0 || views.len() < left {
        return false;
    }
    for (index, view) in views.iter().enumerate().take(views.len() + 1 - left) {
        let union: Vec<_> = covered.iter().zip(view).map(|(&a, &b)| a || b).collect();
        if covers(&views[index + 1..], target, &union, left - 1) {
            return true;
        }
    }
    false
}

fn setup_access(
    mesh: &Mesh,
    faces: &[[Point; 3]],
    bounds: [Point; 2],
    setups: &[Point],
) -> Result<(String, Vec<String>), String> {
    let query = QueryMesh::new(mesh).map_err(|error| error.to_string())?;
    let max_distance = norm(delta(bounds[1], bounds[0])) + 1.0;
    let mut views = vec![vec![false; faces.len()]; setups.len()];
    let mut visible = vec![false; faces.len()];
    let mut blind_area = 0.0;
    let mut first_blind = None;
    for (i, &[a, b, c]) in faces.iter().enumerate() {
        let normal = cross(delta(b, a), delta(c, a));
        let length = norm(normal);
        if length == 0.0 {
            visible[i] = true;
            views.iter_mut().for_each(|view| view[i] = true);
            continue;
        }
        let normal = normal.map(|x| x / length);
        let center = std::array::from_fn(|axis| (a[axis] + b[axis] + c[axis]) / 3.0);
        let origin = std::array::from_fn(|axis| center[axis] + 0.001 * normal[axis]);
        for (setup, view) in setups.iter().zip(&mut views) {
            if dot(normal, *setup) > -1e-6
                && query
                    .cast_ray(&QueryPose::IDENTITY, origin, *setup, max_distance)
                    .map_err(|error| error.to_string())?
                    .is_none()
            {
                view[i] = true;
                visible[i] = true;
            }
        }
        if !visible[i] {
            blind_area += length / 2.0;
            first_blind.get_or_insert(center);
        }
    }
    let empty = vec![false; faces.len()];
    let count = (1..=views.len())
        .find(|&n| covers(&views, &visible, &empty, n))
        .unwrap_or(views.len());
    let mut findings = Vec::new();
    if let Some([x, y, z]) = first_blind {
        let blind = visible.iter().filter(|&&seen| !seen).count();
        findings.push(format!(
            "undercut: {blind} faces not reachable from any setup direction ({blind_area:.1} mm2) e.g. at ({x:.1}, {y:.1}, {z:.1}) -- Hint: add the setup direction that sees them to setups, or open the feature to a declared side"
        ));
    }
    Ok((
        format!("setups needed {count} of {}", setups.len()),
        findings,
    ))
}

pub(super) fn check(
    name: &str,
    spec: &Value,
    build: &Path,
) -> Result<(Vec<String>, Vec<String>, bool), String> {
    let radius = positive(spec, "tool_radius_mm", None)?;
    let reach = positive(spec, "tool_length_mm", None)?;
    let hole_ratio = positive(spec, "max_hole_depth_ratio", Some(4.0))?;
    let axis = spec
        .get("tool_axis")
        .map_or(Ok([0.0, 0.0, 1.0]), direction)?;
    let path = super::mesh_path(build, name)?;
    if !path.is_file() {
        return Err(format!("no mesh {}", path.display()));
    }
    let mesh = scad_mesh::load(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    if !mesh.topology().is_volume {
        return Err(format!("{} is not a closed solid mesh", path.display()));
    }
    let bounds = mesh.metrics().bounds.ok_or("mesh has no bounds")?;
    let faces: Vec<_> = mesh
        .faces
        .iter()
        .map(|face| face.map(|i| mesh.vertices[i as usize]))
        .filter(|vertices| !stock_face(vertices, bounds))
        .collect();
    let mut info = vec![format!("tool R {radius}, reach {reach}")];
    let mut findings = Vec::new();
    if let Some(value) = spec.get("setups") {
        let values = value
            .as_array()
            .filter(|dirs| !dirs.is_empty())
            .ok_or("setups is empty or invalid")?;
        let setups = values
            .iter()
            .map(direction)
            .collect::<Result<Vec<_>, _>>()?;
        let (measure, problems) = setup_access(&mesh, &faces, bounds, &setups)?;
        info.push(measure);
        findings = problems;
    }
    let verified = if faces.is_empty() {
        info.push("pocket depth 0.00".into());
        true
    } else {
        match super::cnc_sections::measure(&mesh, axis, radius, reach, hole_ratio) {
            Ok((measurements, problems, verified)) => {
                info.extend(measurements);
                findings.extend(problems);
                verified
            }
            Err(error) => {
                info.push(format!("cannot verify CNC sections: {error}"));
                false
            }
        }
    };
    Ok((info, findings, verified))
}
