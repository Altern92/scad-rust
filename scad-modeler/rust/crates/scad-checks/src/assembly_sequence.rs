use scad_core::{Outcome, Verdict, num};
use scad_mesh::{
    Mesh, Point,
    query::{QueryMesh, QueryPose, intersects},
    sampling::sample_face_indices_seed_zero,
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub const EXIT_MAP: scad_core::ExitMap = scad_core::ExitMap {
    pass: 0,
    fail: 3,
    degraded: Some(2),
    usage: 4,
    extra: &[("no-positioned", 0), ("none", 0)],
};

type Bounds = [Point; 2];

fn add(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] + b[i])
}

fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}

fn scale(a: Point, factor: f64) -> Point {
    a.map(|coordinate| coordinate * factor)
}

fn dot(a: Point, b: Point) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}

fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalize(a: Point) -> Option<Point> {
    let len = dot(a, a).sqrt();
    (len > 0.0 && len.is_finite()).then(|| scale(a, len.recip()))
}

fn directions() -> Vec<Point> {
    let mut result = vec![
        [1.0, 0.0, 0.0],
        [-1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, -1.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, 0.0, -1.0],
    ];
    for x in -1_i32..=1 {
        for y in -1_i32..=1 {
            for z in -1_i32..=1 {
                if x.abs() + y.abs() + z.abs() >= 2 {
                    result.push([f64::from(x), f64::from(y), f64::from(z)]);
                }
            }
        }
    }
    let golden_angle = std::f64::consts::PI * (3.0 - 5.0_f64.sqrt());
    for i in 0..30 {
        let i = f64::from(i);
        let z = 1.0 - 2.0 * (i + 0.5) / 30.0;
        let r = (1.0 - z * z).sqrt();
        let (sine, cosine) = (golden_angle * i).sin_cos();
        result.push([r * cosine, r * sine, z]);
    }
    result.into_iter().filter_map(normalize).collect()
}

fn travel(moving: Bounds, stationary: Bounds, direction: Point) -> f64 {
    let mut lo: f64 = 0.0;
    let mut hi = f64::INFINITY;
    for (axis, d) in direction.into_iter().enumerate() {
        let a = moving[0][axis] - stationary[1][axis];
        let b = moving[1][axis] - stationary[0][axis];
        if d.abs() < 1e-12 {
            if a >= 0.0 || b <= 0.0 {
                return 0.0;
            }
        } else {
            let (start, end) = (-a / d, -b / d);
            lo = lo.max(start.min(end));
            hi = hi.min(start.max(end));
        }
    }
    if lo < hi { hi } else { 0.0 }
}

struct Part {
    bounds: Bounds,
    surface: std::rc::Rc<QueryMesh>,
    eroded: QueryMesh,
    wall: f64,
}

impl Part {
    // Numeric values are bounded by the validated geometry and sampling limits in this routine.
    #[allow(clippy::cast_possible_truncation)]
    fn build(mesh: &Mesh, clearance: f64, surface: std::rc::Rc<QueryMesh>) -> Result<Self, String> {
        let bounds = mesh.metrics().bounds.ok_or("empty")?;
        let mut inward_distances = Vec::new();
        let mut selected = vec![false; mesh.faces.len()];
        for i in sample_face_indices_seed_zero(mesh.faces.len(), mesh.faces.len().min(1500)) {
            selected[i] = true;
        }
        let mut vertex_normals = vec![[0.0; 3]; mesh.vertices.len()];
        for (face_index, face) in mesh.faces.iter().enumerate() {
            let [a, b, c] = face.map(|index| mesh.vertices[index as usize]);
            let Some(normal) = normalize(cross(sub(b, a), sub(c, a))) else {
                continue;
            };
            for (index, left, right) in [
                (0, sub(b, a), sub(c, a)),
                (1, sub(a, b), sub(c, b)),
                (2, sub(a, c), sub(b, c)),
            ] {
                if let (Some(left), Some(right)) = (normalize(left), normalize(right)) {
                    let i = face[index] as usize;
                    let angle = dot(left, right).clamp(-1.0, 1.0).acos();
                    vertex_normals[i] = add(vertex_normals[i], scale(normal, angle));
                }
            }
            if selected[face_index] {
                let origin = sub(scale(add(add(a, b), c), 1.0 / 3.0), scale(normal, 1.0e-4));
                match surface.cast_ray(&QueryPose::IDENTITY, origin, scale(normal, -1.0), f64::MAX)
                {
                    Ok(Some(hit)) => inward_distances.push(hit.distance),
                    Ok(None) => {}
                    Err(error) => return Err(error.to_string()),
                }
            }
        }
        let wall = if inward_distances.is_empty() {
            sub(bounds[1], bounds[0])
                .into_iter()
                .fold(f64::INFINITY, f64::min)
        } else {
            inward_distances.sort_by(f64::total_cmp);
            let rank = (inward_distances.len() - 1) as f64 * 0.02;
            let (lower, upper) = (rank.floor() as usize, rank.ceil() as usize);
            inward_distances[lower]
                + (rank.fract() * (inward_distances[upper] - inward_distances[lower]))
        };
        let eroded_vertices = mesh
            .vertices
            .iter()
            .copied()
            .zip(vertex_normals)
            .map(|(point, normal)| {
                sub(
                    point,
                    scale(normalize(normal).unwrap_or_default(), clearance),
                )
            })
            .collect();
        let eroded = QueryMesh::new(&Mesh {
            vertices: eroded_vertices,
            faces: mesh.faces.clone(),
        })
        .map_err(|error| error.to_string())?;
        Ok(Self {
            bounds,
            surface,
            eroded,
            wall,
        })
    }
}

#[derive(Default)]
struct Exceptions {
    skipped: BTreeMap<String, (&'static str, String)>,
    press_fit: BTreeMap<String, BTreeMap<String, Point>>,
}

impl Exceptions {
    fn parse(path: &Path) -> Result<Self, String> {
        if !path.is_file() {
            return Ok(Self::default());
        }
        let source = fs::read_to_string(path).map_err(|e| e.to_string())?;
        let doc: Value = serde_json::from_str(&source).map_err(|e| e.to_string())?;
        if !doc.is_object() {
            return Err("expected an object".into());
        }
        let mut result = Self::default();
        for kind in ["inserted_before", "flex"] {
            for entry in declarations(&doc, kind)? {
                let part = part_name(entry.get("part").ok_or("'part'")?)?;
                let reason = entry
                    .get("reason")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("no reason given");
                result.skipped.insert(part, (kind, reason.to_owned()));
            }
        }
        for entry in declarations(&doc, "press_fit")? {
            let pair = entry
                .get("pair")
                .ok_or("'pair'")?
                .as_array()
                .and_then(|values| <&[Value; 2]>::try_from(values.as_slice()).ok())
                .ok_or("press_fit pair must contain two part names")?;
            let [a, b] = [part_name(&pair[0])?, part_name(&pair[1])?];
            let direction = entry.get("direction").ok_or("'direction'")?;
            let direction = normalize(num::finite_array::<3>(direction, "press_fit direction")?)
                .unwrap_or_default();
            result
                .press_fit
                .entry(a.clone())
                .or_default()
                .insert(b.clone(), direction);
            result.press_fit.entry(b).or_default().insert(a, direction);
        }
        Ok(result)
    }

    fn declared(&self, part: &str, direction: Point) -> BTreeSet<&str> {
        self.press_fit
            .get(&part.to_lowercase())
            .into_iter()
            .flatten()
            .filter(|(_, axis)| dot(**axis, direction).abs() >= 0.999)
            .map(|(other, _)| other.as_str())
            .collect()
    }
}

fn declarations<'a>(doc: &'a Value, key: &str) -> Result<&'a [Value], String> {
    match doc.get(key) {
        None => Ok(&[]),
        Some(value) => value
            .as_array()
            .map(Vec::as_slice)
            .ok_or_else(|| format!("{key} must be an array")),
    }
}

fn part_name(value: &Value) -> Result<String, String> {
    value
        .as_str()
        .map(str::to_lowercase)
        .ok_or_else(|| "expected a part name".into())
}

struct Search<'a> {
    parts: BTreeMap<String, Part>,
    directions: Vec<Point>,
    exceptions: &'a Exceptions,
    step: f64,
    time_budget: f64,
    started: Instant,
}

enum SearchError {
    Time,
    Geometry(String),
}

impl Search<'_> {
    // Numeric values are bounded by the validated geometry and sampling limits in this routine.
    #[allow(clippy::cast_possible_truncation)]
    fn can_leave(
        &self,
        moving: &str,
        remaining: &BTreeSet<&str>,
        ignored: impl Fn(Point, &str) -> bool,
    ) -> Result<Option<Point>, SearchError> {
        let part = &self.parts[moving];
        let obstacles: Vec<_> = remaining
            .iter()
            .copied()
            .filter(|name| *name != moving)
            .collect();
        if obstacles.is_empty() {
            return Ok(self.directions.first().copied());
        }
        'direction: for &direction in &self.directions {
            let travel = obstacles
                .iter()
                .map(|name| travel(part.bounds, self.parts[*name].bounds, direction))
                .fold(0.0, f64::max);
            for index in 1..=((travel / self.step).ceil() as usize).saturating_add(1) {
                if self.started.elapsed().as_secs_f64() > self.time_budget {
                    return Err(SearchError::Time);
                }
                let [x, y, z] = scale(
                    direction,
                    (index as f64 * self.step).min(travel + self.step),
                );
                let pose = QueryPose::translation(x, y, z);
                for name in &obstacles {
                    if !ignored(direction, name)
                        && intersects(
                            &part.eroded,
                            &pose,
                            &self.parts[*name].surface,
                            &QueryPose::IDENTITY,
                        )
                        .map_err(|error| SearchError::Geometry(error.to_string()))?
                    {
                        continue 'direction;
                    }
                }
            }
            return Ok(Some(direction));
        }
        Ok(None)
    }

    fn find_order(&self, mut lines: Vec<String>) -> Outcome {
        let mut remaining: BTreeSet<_> = self.parts.keys().map(String::as_str).collect();
        let mut overlap: BTreeMap<&str, BTreeSet<&str>> = self
            .parts
            .keys()
            .map(|name| (name.as_str(), BTreeSet::new()))
            .collect();
        for (name, part) in &self.parts {
            for (other, fixed) in self.parts.iter().filter(|(other, _)| *other != name) {
                match intersects(
                    &part.eroded,
                    &QueryPose::IDENTITY,
                    &fixed.surface,
                    &QueryPose::IDENTITY,
                ) {
                    Ok(true) => {
                        overlap.entry(name).or_default().insert(other);
                        overlap.entry(other).or_default().insert(name);
                    }
                    Ok(false) => {}
                    Err(error) => return geometry_error(lines, error.to_string()),
                }
            }
        }
        let mut order = Vec::new();
        let mut verified = Vec::new();
        let mut unverified = Vec::new();
        while !remaining.is_empty() {
            let mut found = None;
            let outcome = |error| match error {
                SearchError::Time => degraded(
                    lines.clone(),
                    format!(
                        "DEGRADED: assembly_sequence, time budget {:.0} s exceeded with {} part(s) left -- not checked",
                        self.time_budget,
                        remaining.len()
                    ),
                ),
                SearchError::Geometry(error) => geometry_error(lines.clone(), error),
            };
            for &name in &remaining {
                match self.can_leave(name, &remaining, |_, _| false) {
                    Ok(Some(direction)) => {
                        found = Some((name, direction));
                        break;
                    }
                    Ok(None) => {}
                    Err(error) => return outcome(error),
                }
                let contacts = &overlap[name];
                if contacts.is_empty() {
                    continue;
                }
                match self.can_leave(name, &remaining, |direction, other| {
                    self.exceptions
                        .declared(name, direction)
                        .contains(other.to_lowercase().as_str())
                }) {
                    Ok(Some(direction)) => {
                        let declared = self.exceptions.declared(name, direction);
                        verified.push(format!(
                            "INFO: assembly_sequence, {name} leaves through declared press fit with {} (interference is checked by the collisions gate)",
                            declared.into_iter().collect::<Vec<_>>().join(", ")
                        ));
                        found = Some((name, direction));
                        break;
                    }
                    Ok(None) => {}
                    Err(error) => return outcome(error),
                }
                match self.can_leave(name, &remaining, |_, other| contacts.contains(other)) {
                    Ok(Some(direction)) => {
                        for other in contacts.intersection(&remaining) {
                            unverified.push(format!("NOT VERIFIED: removal of {name} needs overlap {name} <-> {other} to separate (press fit / snap); declare it under \"press_fit\" in assembly.json or fix the overlap"));
                        }
                        found = Some((name, direction));
                        break;
                    }
                    Ok(None) => {}
                    Err(error) => return outcome(error),
                }
            }
            let Some((name, direction)) = found else {
                lines.push(format!(
                    "FAIL: assembly_sequence, trapped: no straight removal direction for {} -- Hint: open a path for the first part to leave (move or split the part that blocks it), or declare it in assembly.json",
                    remaining.iter().copied().collect::<Vec<_>>().join(", ")
                ));
                lines.extend(remaining.iter().map(|name| format!("FAIL: part {name} is trapped: no straight removal direction -- Hint: open a path for it, or declare it in assembly.json (\"inserted_before\" / \"flex\" / \"press_fit\") with a reason")));
                lines.push("Fix: open a path, or declare the part in assembly.json (\"inserted_before\" / \"flex\" / \"press_fit\") with a reason.".into());
                return Outcome::new(Verdict::Fail, lines);
            };
            remaining.remove(name);
            order.push((name, direction));
        }
        lines.extend(verified);
        if !unverified.is_empty() {
            lines.extend(unverified);
            return Outcome::new(Verdict::Degraded("unverified overlaps".into()), lines);
        }
        let excluded = if self.exceptions.skipped.is_empty() {
            String::new()
        } else {
            format!(", {} excepted", self.exceptions.skipped.len())
        };
        lines.push(format!(
            "PASS: assembly_sequence, {} part(s) can be removed one by one{excluded}",
            order.len()
        ));
        for (index, (name, [x, y, z])) in order.into_iter().enumerate() {
            lines.push(format!(
                "  {}. {name} along ({x:+.2}, {y:+.2}, {z:+.2})",
                index + 1
            ));
        }
        lines.push(
            "Assembly order = reverse of the above. Straight translations only; one static check."
                .into(),
        );
        Outcome::new(Verdict::Pass, lines)
    }
}

fn degraded(mut lines: Vec<String>, message: String) -> Outcome {
    lines.push(message);
    Outcome::new(Verdict::Degraded("assembly sequence".into()), lines)
}

fn geometry_error(lines: Vec<String>, message: String) -> Outcome {
    degraded(
        lines,
        format!("DEGRADED: assembly_sequence, geometry query failed: {message} -- not checked"),
    )
}

fn usage(message: String) -> Outcome {
    Outcome::new(Verdict::Usage(message.clone()), vec![])
        .with_stderr(vec![format!("ERROR: {message}")])
}

pub fn run(
    project: &Path,
    positioned: Option<&Path>,
    exceptions: Option<&Path>,
    clearance: f64,
    time_budget: f64,
) -> Outcome {
    run_with_assets(
        project,
        positioned,
        exceptions,
        clearance,
        time_budget,
        None,
    )
}

pub(crate) fn run_with_assets(
    project: &Path,
    positioned: Option<&Path>,
    exceptions: Option<&Path>,
    clearance: f64,
    time_budget: f64,
    mut assets: Option<&mut crate::mesh_assets::MeshAssets>,
) -> Outcome {
    let default_positioned = project.join("build/positioned");
    let positioned = positioned
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(&default_positioned);
    let stls: BTreeMap<String, PathBuf> = fs::read_dir(positioned)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "stl"))
        .filter_map(|path| Some((path.file_stem()?.to_str()?.to_owned(), path)))
        .collect();
    if stls.is_empty() {
        return Outcome::new(
            Verdict::Inconclusive("no-positioned".into()),
            vec![format!(
                "SKIP: assembly_sequence, no positioned STLs in {} (run validate_scad.sh --all) -- not checked",
                positioned.display()
            )],
        );
    }
    let default_exceptions = project.join("assembly.json");
    let exc_path = exceptions
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(&default_exceptions);
    let exceptions = match Exceptions::parse(exc_path) {
        Ok(exceptions) => exceptions,
        Err(error) => return usage(format!("{}: {error}", exc_path.display())),
    };
    let stems: BTreeSet<_> = stls.keys().map(|name| name.to_lowercase()).collect();
    let names: BTreeSet<_> = exceptions
        .skipped
        .keys()
        .chain(exceptions.press_fit.keys())
        .cloned()
        .collect();
    let gone: Vec<_> = names.difference(&stems).map(String::as_str).collect();
    if !gone.is_empty() {
        return usage(format!(
            "{} names no such positioned part: {}",
            exc_path.display(),
            gone.join(", ")
        ));
    }
    let mut parts = BTreeMap::new();
    for (name, path) in stls {
        if exceptions.skipped.contains_key(&name.to_lowercase()) {
            continue;
        }
        let result = match if let Some(assets) = assets.as_deref_mut() {
            assets.load(&path)
        } else {
            scad_mesh::load(&path).map(std::rc::Rc::new)
        } {
            Ok(mesh) => {
                let query = if let Some(assets) = assets.as_deref() {
                    assets
                        .query(&path, &mesh)
                        .map_err(|error| error.to_string())
                } else {
                    QueryMesh::new(&mesh)
                        .map(std::rc::Rc::new)
                        .map_err(|error| error.to_string())
                };
                query.and_then(|query| Part::build(&mesh, clearance, query))
            }
            Err(error) => Err(error.to_string()),
        };
        match result {
            Ok(part) => {
                parts.insert(name, part);
            }
            Err(error) => {
                return degraded(
                    vec![],
                    format!(
                        "DEGRADED: assembly_sequence, cannot read {}: {error} -- not checked",
                        path.display()
                    ),
                );
            }
        }
    }
    if parts.is_empty() {
        return Outcome::new(
            Verdict::NotApplicable("none".into()),
            vec![
                "SKIP: assembly_sequence, every part is excepted in assembly.json -- not checked"
                    .into(),
            ],
        );
    }
    let lines = exceptions
        .skipped
        .iter()
        .map(|(name, (kind, reason))| {
            format!("INFO: assembly_sequence, {name} skipped ({kind}): {reason}")
        })
        .collect();
    let wall = parts
        .values()
        .map(|part| part.wall)
        .fold(f64::INFINITY, f64::min);
    let step = (0.5 * if wall == 0.0 { 1.0 } else { wall }).max(0.1);
    let search = Search {
        parts,
        directions: directions(),
        exceptions: &exceptions,
        step,
        time_budget,
        started: Instant::now(),
    };
    search.find_order(lines)
}

#[cfg(test)]
mod formula_registry_tests {
    use super::travel;
    #[test]
    fn formula_geo_007_reference_directional_travel() {
        assert_eq!(
            travel(
                [[0., 0., 0.], [1., 1., 1.]],
                [[4., 5., 0.], [6., 7., 2.]],
                [0.6, 0.8, 0.]
            ),
            8.75
        );
    }
    #[test]
    fn formula_geo_007_negative_blocked_direction_zero_travel() {
        assert_eq!(
            travel(
                [[0., 0., 0.], [1., 1., 1.]],
                [[0.5, 2., 0.], [2., 3., 1.]],
                [1., 0., 0.]
            ),
            0.
        );
    }
}
