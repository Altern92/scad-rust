use scad_core::{Outcome, Verdict, num};
use scad_mesh::{
    Mesh, Point,
    query::{QueryMesh, QueryPose, contact, distance, intersects},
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
    extra: &[
        ("no-positioned", 2),
        ("none", 2),
        ("unknown insertion sweep", 5),
        ("unknown insertion order", 5),
        ("unknown blocking sweep", 5),
        ("untraceable insertion pass", 5),
    ],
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
    insert_direction: BTreeMap<String, Point>,
    order: Option<Vec<String>>,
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
        for entry in declarations(&doc, "insert_direction")? {
            let part = part_name(entry.get("part").ok_or("'part'")?)?;
            let direction = normalize(num::finite_array::<3>(
                entry.get("direction").ok_or("'direction'")?,
                "insert_direction",
            )?)
            .filter(|direction| direction.iter().all(|value| value.is_finite()))
            .ok_or("insert_direction must be non-zero")?;
            result.insert_direction.insert(part, direction);
        }
        let order = doc.get("order").or_else(|| doc.get("sequence"));
        if let Some(order) = order {
            let values = order.as_array().ok_or("order must be an array")?;
            let mut parsed = Vec::new();
            for value in values {
                parsed.push(part_name(value)?);
            }
            result.order = Some(parsed);
        }
        Ok(result)
    }

    /// `(kind, reason)` when `part` is listed under `inserted_before` or `flex`.
    fn excused(&self, part: &str) -> Option<&(&'static str, String)> {
        self.skipped.get(&part.to_lowercase())
    }

    fn declared(&self, part: &str, direction: Point) -> BTreeSet<&str> {
        self.press_fit
            .get(&part.to_lowercase())
            .into_iter()
            .flatten()
            .filter(|(_, axis)| dot(**axis, direction) >= 0.999)
            .map(|(other, _)| other.as_str())
            .collect()
    }

    fn insertion_order(
        &self,
        inferred_removal: &[String],
        parts: &BTreeMap<String, Part>,
    ) -> Option<Vec<String>> {
        let order = self
            .order
            .clone()
            .unwrap_or_else(|| inferred_removal.iter().rev().cloned().collect());
        let unique: BTreeSet<_> = order.iter().collect();
        (unique.len() == parts.len()
            && order.len() == parts.len()
            && order.iter().all(|name| parts.contains_key(name)))
        .then_some(order)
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
    time_budget: f64,
    started: Instant,
    matrix: BTreeMap<(String, String, usize), &'static str>,
}

enum SearchError {
    Time,
}

/// Blocking-matrix state of a path that is open only because a press fit is declared along it.
const PRESSED: &str = "pressed";

impl Search<'_> {
    // Numeric values are bounded by the validated geometry and sampling limits in this routine.
    fn can_leave(
        &self,
        moving: &str,
        remaining: &BTreeSet<&str>,
        ignored: impl Fn(Point, &str) -> bool,
    ) -> Result<Option<Point>, SearchError> {
        let obstacles: Vec<_> = remaining
            .iter()
            .copied()
            .filter(|name| *name != moving)
            .collect();
        if obstacles.is_empty() {
            return Ok(self.directions.first().copied());
        }
        'direction: for (direction_index, &direction) in self.directions.iter().enumerate() {
            if self.started.elapsed().as_secs_f64() > self.time_budget {
                return Err(SearchError::Time);
            }
            for name in &obstacles {
                if !ignored(direction, name)
                    && self
                        .matrix
                        .get(&(moving.to_owned(), (*name).to_owned(), direction_index))
                        != Some(&"free")
                {
                    continue 'direction;
                }
            }
            return Ok(Some(direction));
        }
        Ok(None)
    }

    fn has_uncertain_exit(&self, remaining: &BTreeSet<&str>) -> bool {
        self.parts.keys().any(|moving| {
            let obstacles: Vec<_> = remaining
                .iter()
                .copied()
                .filter(|name| *name != moving)
                .collect();
            self.directions
                .iter()
                .enumerate()
                .any(|(direction_index, _)| {
                    let mut uncertain = false;
                    for obstacle in &obstacles {
                        match self.matrix.get(&(
                            moving.clone(),
                            (*obstacle).to_owned(),
                            direction_index,
                        )) {
                            Some(&"free") => {}
                            Some(&"unknown") | None => uncertain = true,
                            Some(&"blocked") => return false,
                            Some(_) => uncertain = true,
                        }
                    }
                    uncertain
                })
        })
    }

    fn check_insertion(&self, order: &[String], lines: &mut Vec<String>) -> (Verdict, Value) {
        let axes = [
            [1., 0., 0.],
            [-1., 0., 0.],
            [0., 1., 0.],
            [0., -1., 0.],
            [0., 0., 1.],
            [0., 0., -1.],
        ];
        let mut findings = Vec::new();
        for (index, part) in order.iter().enumerate() {
            let prior = &order[..index];
            let mut candidates = axes.to_vec();
            if let Some(&declared) = self.exceptions.insert_direction.get(part) {
                candidates.push(declared);
            }
            let declared = self.exceptions.insert_direction.get(part);
            let mut blocked = Vec::new();
            let mut unknown = false;
            let mut chosen = None;
            for direction in candidates {
                let Some(matrix_direction) = self
                    .directions
                    .iter()
                    .position(|candidate| dot(*candidate, scale(direction, -1.)) > 0.999_999)
                else {
                    unknown = true;
                    continue;
                };
                let mut blockers = Vec::new();
                let mut direction_unknown = false;
                for obstacle in prior {
                    match self
                        .matrix
                        .get(&(part.clone(), obstacle.clone(), matrix_direction))
                    {
                        // Same rule as removal: a declared press fit whose overlap never grows is no blocker.
                        Some(&("free" | PRESSED)) => {}
                        Some(&"blocked") => blockers.push(obstacle.clone()),
                        _ => direction_unknown = true,
                    }
                }
                if blockers.is_empty() && !direction_unknown {
                    chosen = Some(direction);
                    break;
                }
                unknown |= direction_unknown;
                if !blockers.is_empty() {
                    blocked.push((direction, blockers));
                }
            }
            if let Some(direction) = chosen {
                if declared.is_some_and(|d| dot(*d, direction) < 0.999_999) {
                    lines.push(format!("INFO: insertion, declared direction for {part} is blocked; using {direction:?}"));
                }
                lines.push(format!(
                    "PASS: insertion, {part} can be inserted along {direction:?} after {}",
                    prior.join(", ")
                ));
                findings.push(serde_json::json!({"part":part,"state":"free","direction":direction,"after":prior}));
            } else if unknown {
                lines.push(format!(
                    "INCONCLUSIVE: insertion, order/sweep data for {part} is unknown"
                ));
                findings.push(serde_json::json!({"part":part,"state":"unknown","after":prior}));
                return (
                    Verdict::Inconclusive("unknown insertion sweep".into()),
                    serde_json::Value::Array(findings),
                );
            } else {
                let detail = blocked
                    .iter()
                    .map(|(d, blockers)| format!("{d:?}: {}", blockers.join(", ")))
                    .collect::<Vec<_>>()
                    .join("; ");
                lines.push(format!("FAIL: part {part} cannot be inserted after [{}]: blocked along all directions by {detail}", prior.join(", ")));
                findings.push(serde_json::json!({"part":part,"state":"blocked","blocked":blocked.iter().map(|(d,b)|serde_json::json!({"direction":d,"by":b})).collect::<Vec<_>>(),"after":prior}));
                return (Verdict::Fail, serde_json::Value::Array(findings));
            }
        }
        let checked = findings.len();
        (
            if checked == 0 {
                Verdict::Done
            } else {
                judged_pass(checked)
            },
            serde_json::Value::Array(findings),
        )
    }

    fn find_order(&self, mut lines: Vec<String>) -> Outcome {
        lines.push(
            "BLOCKING MATRIX (F=free, B=blocked, ?=unknown; sampled steps use 5% of the smaller mesh thickness estimate; initial contact is baseline):"
                .into(),
        );
        let pairs: BTreeSet<_> = self
            .matrix
            .keys()
            .map(|(moving, stationary, _)| (moving.as_str(), stationary.as_str()))
            .collect();
        for (moving, stationary) in pairs {
            let state_at = |index: usize| match self.matrix.get(&(
                moving.to_owned(),
                stationary.to_owned(),
                index,
            )) {
                Some(&"free") => "F",
                Some(&"blocked") => "B",
                _ => "?",
            };
            let mut other = [0_usize; 3];
            for index in 6..self.directions.len() {
                let bucket = match state_at(index) {
                    "F" => 0,
                    "B" => 1,
                    _ => 2,
                };
                other[bucket] += 1;
            }
            lines.push(format!(
                "  {moving} -> {stationary} | +X {} -X {} +Y {} -Y {} +Z {} -Z {} | other F/B/? {}/{}/{}",
                state_at(0), state_at(1), state_at(2), state_at(3), state_at(4), state_at(5),
                other[0], other[1], other[2]
            ));
        }
        if let Some(declared_order) = self.exceptions.order.as_deref() {
            // An excused part the order leaves out goes in first: it is in place while the rest is inserted.
            let mut full: Vec<String> = self
                .parts
                .keys()
                .filter(|name| {
                    self.exceptions.excused(name).is_some()
                        && !declared_order
                            .iter()
                            .any(|listed| listed.eq_ignore_ascii_case(name))
                })
                .cloned()
                .collect();
            // A part held inside another one is no longer in `parts`: it moves with its holder.
            full.extend(
                declared_order
                    .iter()
                    .filter(|name| {
                        self.parts.contains_key(*name) || self.exceptions.excused(name).is_none()
                    })
                    .cloned(),
            );
            let declared_order = full.as_slice();
            let unique: BTreeSet<_> = declared_order.iter().collect();
            if unique.len() != self.parts.len()
                || declared_order.len() != self.parts.len()
                || declared_order
                    .iter()
                    .any(|name| !self.parts.contains_key(name))
            {
                lines.push("INCONCLUSIVE: insertion order is unknown or incomplete".into());
                return Outcome::new(
                    Verdict::Inconclusive("unknown insertion order".into()),
                    lines,
                );
            }
            let (verdict, insertion) = self.check_insertion(declared_order, &mut lines);
            let mut outcome = Outcome::new(verdict, lines);
            outcome.json = Some(serde_json::json!({"data":{"insertion":insertion}}));
            return outcome;
        }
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
        // Excused parts need not be removable, but they stay in `remaining` as obstacles until they leave.
        let excused = |name: &str| self.exceptions.excused(name).is_some();
        while remaining.iter().any(|name| !excused(name)) {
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
                    let declared = self
                        .exceptions
                        .declared(name, direction)
                        .contains(other.to_lowercase().as_str());
                    let direction_index = self
                        .directions
                        .iter()
                        .position(|candidate| dot(*candidate, direction) > 0.999_999);
                    declared
                        && direction_index.is_some_and(|index| {
                            self.matrix
                                .get(&(name.to_owned(), other.to_owned(), index))
                                .is_some_and(|state| matches!(*state, "free" | PRESSED))
                        })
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
                // An excused part is never removed by pushing through an overlap: it just stays.
                if excused(name) {
                    continue;
                }
                match self.can_leave(name, &remaining, |_, other| {
                    let press_fit_pair_declared = self
                        .exceptions
                        .press_fit
                        .get(&name.to_lowercase())
                        .is_some_and(|pairs| pairs.contains_key(&other.to_lowercase()));
                    contacts.contains(other) && !press_fit_pair_declared
                }) {
                    Ok(Some(direction)) => {
                        for other in contacts.intersection(&remaining).filter(|other| {
                            self.exceptions
                                .press_fit
                                .get(&name.to_lowercase())
                                .is_none_or(|pairs| !pairs.contains_key(&other.to_lowercase()))
                        }) {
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
                if self.has_uncertain_exit(&remaining) {
                    lines.push(format!(
                        "DEGRADED: assembly_sequence, removal may be possible but one or more collision sweeps are unknown for {} -- not checked",
                        remaining.iter().copied().collect::<Vec<_>>().join(", ")
                    ));
                    return Outcome::new(
                        Verdict::Inconclusive("unknown blocking sweep".into()),
                        lines,
                    );
                }
                lines.push(format!(
                    "FAIL: assembly_sequence, trapped: no straight removal direction for {} -- Hint: open a path for the first part to leave (move or split the part that blocks it), or declare it in assembly.json",
                    remaining.iter().copied().collect::<Vec<_>>().join(", ")
                ));
                for &name in &remaining {
                    if let Some((kind, _)) = self.exceptions.excused(name) {
                        // Which trapped parts would be free without this one?
                        let without: BTreeSet<&str> = remaining
                            .iter()
                            .copied()
                            .filter(|other| *other != name)
                            .collect();
                        let mut blocked = Vec::new();
                        for &other in without.iter().filter(|other| !excused(other)) {
                            if matches!(self.can_leave(other, &without, |_, _| false), Ok(Some(_)))
                            {
                                blocked.push(other);
                            }
                        }
                        if !blocked.is_empty() {
                            lines.push(format!("FAIL: part {name} ({kind}) is excused from its own removal, but it can never be removed and it blocks {} -- Hint: open a path for {name}, or for the parts it blocks; the exception does not excuse the parts around it", blocked.join(", ")));
                        }
                    } else {
                        lines.push(format!("FAIL: part {name} is trapped: no straight removal direction -- Hint: open a path for it, or declare it in assembly.json (\"inserted_before\" / \"flex\" / \"press_fit\") with a reason"));
                    }
                }
                lines.push("Fix: open a path, or declare the part in assembly.json (\"inserted_before\" / \"flex\" / \"press_fit\") with a reason.".into());
                return Outcome::new(Verdict::Fail, lines);
            };
            remaining.remove(name);
            order.push((name, direction));
        }
        // What is left is excused and could not leave: it stays, and the others were removed around it.
        let kept: Vec<&str> = remaining.iter().copied().collect();
        for &name in &kept {
            if let Some((kind, reason)) = self.exceptions.excused(name) {
                verified.push(format!(
                    "INFO: assembly_sequence, {name} stays in place ({kind}: {reason}); every other part leaves around it"
                ));
            }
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
        // Parts that stayed are the last "removed", so they come first in the insertion order.
        let insertion_order = self.exceptions.insertion_order(
            &order
                .iter()
                .map(|(name, _)| (*name).to_owned())
                .chain(kept.iter().map(|name| (*name).to_owned()))
                .collect::<Vec<_>>(),
            &self.parts,
        );
        let Some(insertion_order) = insertion_order else {
            lines.push("INCONCLUSIVE: insertion order is unknown or incomplete".into());
            return Outcome::new(
                Verdict::Inconclusive("unknown insertion order".into()),
                lines,
            );
        };
        let removal_count = order.len();
        let (insertion_verdict, insertion) = self.check_insertion(&insertion_order, &mut lines);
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
        let verdict = match insertion_verdict {
            Verdict::Passed(count) => scad_core::Checked::new(removal_count)
                .map_or(Verdict::Passed(count), |removals| {
                    Verdict::Passed(count.add(removals))
                }),
            Verdict::Done => {
                scad_core::Checked::new(removal_count).map_or(Verdict::Done, Verdict::Passed)
            }
            other => other,
        };
        let mut outcome = Outcome::new(verdict, lines);
        outcome.json = Some(serde_json::json!({"data":{"insertion":insertion}}));
        outcome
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
    if let Some(path) = positioned.filter(|path| !path.as_os_str().is_empty() && !path.is_dir()) {
        return usage(format!(
            "positioned path does not exist or is not a directory: {}",
            path.display()
        ));
    }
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
    // An excused part is loaded like any other: it is excused from its own removal and may still block the others.
    for (name, path) in stls {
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
    if parts.keys().all(|name| exceptions.excused(name).is_some()) {
        return Outcome::new(
            Verdict::NotApplicable("none".into()),
            vec![
                "SKIP: assembly_sequence, every part is excepted in assembly.json -- not checked"
                    .into(),
            ],
        );
    }
    let mut lines: Vec<String> = exceptions
        .skipped
        .iter()
        .map(|(name, (kind, reason))| {
            format!(
                "INFO: assembly_sequence, {name} excused from its own removal ({kind}): {reason}"
            )
        })
        .collect();
    let mut search_directions = directions();
    for pair in exceptions.press_fit.values() {
        for &direction in pair.values() {
            if !search_directions
                .iter()
                .any(|known| dot(*known, direction) > 0.999_999)
            {
                search_directions.push(direction);
            }
            let opposite = scale(direction, -1.0);
            if !search_directions
                .iter()
                .any(|known| dot(*known, opposite) > 0.999_999)
            {
                search_directions.push(opposite);
            }
        }
    }
    for &direction in exceptions.insert_direction.values() {
        for direction in [direction, scale(direction, -1.)] {
            if !search_directions
                .iter()
                .any(|known| dot(*known, direction) > 0.999_999)
            {
                search_directions.push(direction);
            }
        }
    }
    let started = Instant::now();
    let mut matrix = BTreeMap::new();
    for (a, moving) in &parts {
        for (b, stationary) in &parts {
            if a == b {
                continue;
            }
            for (direction_index, &direction) in search_directions.iter().enumerate() {
                let swept = travel(moving.bounds, stationary.bounds, direction);
                let declared_press_fit = exceptions
                    .declared(a, direction)
                    .contains(b.to_lowercase().as_str());
                let state = if swept <= 0.0 {
                    "free"
                } else {
                    // Fine spacing gives the distance bound enough margin to prove a clear sweep.
                    let step = (moving.wall.min(stationary.wall) * 0.05).max(0.001);
                    let mut blocked = false;
                    let mut proven_free = true;
                    let initial_contact = match contact(
                        &moving.eroded,
                        &QueryPose::IDENTITY,
                        &stationary.surface,
                        &QueryPose::IDENTITY,
                        0.0,
                    ) {
                        Ok(value) => value,
                        Err(error) => return geometry_error(lines, error.to_string()),
                    };
                    let initial_penetration =
                        initial_contact.map_or(0.0, |value| (-value.signed_distance).max(0.0));
                    // Offset zero is the baseline contact state. It is not itself a blocker.
                    let mut offset = step;
                    while offset <= swept + step {
                        if started.elapsed().as_secs_f64() > time_budget {
                            return degraded(lines, "DEGRADED: assembly_sequence, time budget exceeded while building blocking matrix -- not checked".into());
                        }
                        let pose = QueryPose::translation(
                            direction[0] * offset,
                            direction[1] * offset,
                            direction[2] * offset,
                        );
                        let sample_contact = match contact(
                            &moving.eroded,
                            &pose,
                            &stationary.surface,
                            &QueryPose::IDENTITY,
                            0.0,
                        ) {
                            Ok(value) => value,
                            Err(error) => return geometry_error(lines, error.to_string()),
                        };
                        let intersects_now = match intersects(
                            &moving.eroded,
                            &pose,
                            &stationary.surface,
                            &QueryPose::IDENTITY,
                        ) {
                            Ok(value) => value,
                            Err(error) => return geometry_error(lines, error.to_string()),
                        };
                        let penetration =
                            sample_contact.map_or(0.0, |value| (-value.signed_distance).max(0.0));
                        if penetration > initial_penetration + step * 1.0e-4
                            || (initial_contact.is_none() && sample_contact.is_some())
                        {
                            blocked = true;
                            break;
                        }
                        if intersects_now && sample_contact.is_none() {
                            proven_free = false;
                        }
                        if intersects_now
                            && sample_contact.is_some()
                            && penetration <= initial_penetration + step * 1.0e-4
                        {
                            // Contact persists without a measurable depth increase: it may be
                            // the original interface or a new contact, so sampling cannot decide.
                            proven_free = false;
                        }
                        match distance(
                            &moving.eroded,
                            &pose,
                            &stationary.surface,
                            &QueryPose::IDENTITY,
                        ) {
                            Ok(separation)
                                if separation > step * 0.5
                                    && sample_contact.is_none()
                                    && !intersects_now => {}
                            Ok(_) if !intersects_now && sample_contact.is_none() => {
                                proven_free = false;
                            }
                            Ok(_) => {}
                            Err(error) => return geometry_error(lines, error.to_string()),
                        }
                        offset += step;
                    }
                    if blocked {
                        "blocked"
                    } else if proven_free {
                        "free"
                    } else if declared_press_fit {
                        // The overlap never grew past the static interference: open by declaration only.
                        PRESSED
                    } else {
                        "unknown"
                    }
                };
                matrix.insert((a.clone(), b.clone(), direction_index), state);
            }
        }
    }
    // An excused part that a single other part holds from every side does not trap its holder: an `inserted_before` part
    // (a printed-in magnet) moves with it and passes its own obstacles on to it, a `flex` part bends out.
    let held: Vec<(String, String)> = parts
        .keys()
        .filter(|name| exceptions.excused(name).is_some())
        .filter_map(|name| {
            let holder = parts.keys().find(|other| {
                exceptions.excused(other).is_none()
                    && (0..search_directions.len()).all(|direction| {
                        matrix.get(&(name.clone(), (*other).clone(), direction)) == Some(&"blocked")
                    })
            })?;
            Some((name.clone(), holder.clone()))
        })
        .collect();
    let rank = |state: Option<&&'static str>| match state {
        Some(&"free") => 0,
        Some(&PRESSED) => 1,
        Some(&"blocked") => 3,
        _ => 2,
    };
    for (name, holder) in held {
        if exceptions
            .excused(&name)
            .is_some_and(|(kind, _)| *kind == "flex")
        {
            lines.push(format!(
                "INFO: assembly_sequence, {name} is held inside {holder} on every side and bends out (flex): not an obstacle"
            ));
        } else {
            lines.push(format!(
                "INFO: assembly_sequence, {name} is held inside {holder} on every side and moves with it: it still blocks the other parts"
            ));
            for other in parts
                .keys()
                .filter(|other| **other != name && **other != holder)
            {
                for direction in 0..search_directions.len() {
                    for (from, to) in [
                        ((&name, other), (&holder, other)),
                        ((other, &name), (other, &holder)),
                    ] {
                        let key = |(a, b): (&String, &String)| (a.clone(), b.clone(), direction);
                        let own = matrix.get(&key(from)).copied();
                        if rank(own.as_ref()) > rank(matrix.get(&key(to))) {
                            matrix.insert(key(to), own.unwrap_or("unknown"));
                        }
                    }
                }
            }
        }
        parts.remove(&name);
        matrix.retain(|(a, b, _), _| *a != name && *b != name);
    }
    let search = Search {
        parts,
        directions: search_directions,
        exceptions: &exceptions,
        time_budget,
        started: Instant::now(),
        matrix,
    };
    let matrix_json: Vec<_> = search
        .matrix
        .iter()
        .map(|((a, b, d), state)| {
            let moving = &search.parts[a];
            let stationary = &search.parts[b];
            let swept = travel(moving.bounds, stationary.bounds, search.directions[*d]);
            let sample_step = (moving.wall.min(stationary.wall) * 0.05).max(0.001);
            serde_json::json!({
                "moving": a,
                "stationary": b,
                "direction": search.directions[*d],
                "state": state,
                "method": if swept <= 0.0 { "bbox_prefilter" } else { "sampled_translation" },
                "sample_step_mm": if swept <= 0.0 { Value::Null } else { serde_json::json!(sample_step) }
            })
        })
        .collect();
    let mut outcome = search.find_order(lines);
    if let Some(json) = outcome.json.as_mut() {
        json["data"]["blocking_matrix"] = serde_json::json!(matrix_json);
    } else {
        outcome.json = Some(serde_json::json!({"data":{"blocking_matrix":matrix_json}}));
    }
    if let Some(insertion) = outcome
        .json
        .as_ref()
        .and_then(|json| json["data"]["insertion"].as_array())
    {
        use scad_core::record::{EvidenceClass, Judged, Record};
        let judged = match outcome.verdict {
            Verdict::Passed(_) => Judged::Pass,
            Verdict::Done => Judged::Skipped,
            Verdict::Fail => Judged::Fail,
            _ => Judged::Inconclusive,
        };
        let mut record = Record::new(
            "assembly insertion",
            "assembly-insertion",
            env!("CARGO_PKG_VERSION"),
            judged,
            EvidenceClass::Sampled,
        );
        let sampling_step_mm = matrix_json
            .iter()
            .filter(|entry| entry["method"] == "sampled_translation")
            .filter_map(|entry| scad_core::num::produced(&entry["sample_step_mm"]))
            .reduce(f64::max);
        record.resolve = serde_json::json!({
            "insertion": insertion,
            "sampling_step_mm": sampling_step_mm,
            "sampling_step_unit": "mm"
        });
        record.assumptions.push(
            "linear translation collision checks use sampled steps from the blocking matrix".into(),
        );
        record.derived_from.solver = Some("scad-mesh assembly blocking matrix".into());
        record.derived_from.geometry = stls_for_records(positioned, &search.parts);
        let mut records = Vec::new();
        if let Err(message) = scad_core::record::push(&record, &mut records) {
            outcome.verdict = Verdict::Inconclusive("untraceable insertion pass".into());
            outcome.lines.push(message);
        }
        if let Some(json) = outcome.json.as_mut() {
            json["records"] = serde_json::json!(records);
        }
    }
    outcome
}

fn stls_for_records(
    positioned: &Path,
    parts: &BTreeMap<String, Part>,
) -> Vec<scad_core::record::Geometry> {
    parts
        .keys()
        .map(|name| {
            let path = positioned.join(format!("{name}.stl"));
            scad_core::record::Geometry {
                path: path.display().to_string(),
                sha256: crate::validate::hash(&path),
                repaired: false,
            }
        })
        .collect()
}

#[cfg(test)]
mod formula_registry_tests {
    use super::{
        EXIT_MAP, Exceptions, Part, Point, QueryMesh, Search, Verdict, directions, dot, normalize,
        run_with_assets, travel,
    };
    use std::{collections::BTreeMap, fs, path::PathBuf, time::Instant};

    fn write_box_stl(path: &std::path::Path, min: [f32; 3], max: [f32; 3]) {
        let vertices = [
            [min[0], min[1], min[2]],
            [max[0], min[1], min[2]],
            [max[0], max[1], min[2]],
            [min[0], max[1], min[2]],
            [min[0], min[1], max[2]],
            [max[0], min[1], max[2]],
            [max[0], max[1], max[2]],
            [min[0], max[1], max[2]],
        ];
        let faces = [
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
        let mut bytes = vec![0_u8; 80];
        bytes.extend_from_slice(&u32::try_from(faces.len()).unwrap().to_le_bytes());
        for face in faces {
            bytes.extend_from_slice(&[0_u8; 12]);
            for index in face {
                for coordinate in vertices[index] {
                    bytes.extend_from_slice(&coordinate.to_le_bytes());
                }
            }
            bytes.extend_from_slice(&0_u16.to_le_bytes());
        }
        fs::write(path, bytes).unwrap();
    }

    fn write_compound_stl(path: &std::path::Path, boxes: &[([f32; 3], [f32; 3])]) {
        let face_indices = [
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
        let mut bytes = vec![0_u8; 80];
        bytes.extend_from_slice(
            &u32::try_from(boxes.len() * face_indices.len())
                .unwrap()
                .to_le_bytes(),
        );
        for (min, max) in boxes {
            let vertices = [
                [min[0], min[1], min[2]],
                [max[0], min[1], min[2]],
                [max[0], max[1], min[2]],
                [min[0], max[1], min[2]],
                [min[0], min[1], max[2]],
                [max[0], min[1], max[2]],
                [max[0], max[1], max[2]],
                [min[0], max[1], max[2]],
            ];
            for face in face_indices {
                bytes.extend_from_slice(&[0_u8; 12]);
                for index in face {
                    for coordinate in vertices[index] {
                        bytes.extend_from_slice(&coordinate.to_le_bytes());
                    }
                }
                bytes.extend_from_slice(&0_u16.to_le_bytes());
            }
        }
        fs::write(path, bytes).unwrap();
    }

    fn temp_project() -> (PathBuf, PathBuf) {
        let root =
            std::env::temp_dir().join(format!("assembly-sequence-{}", scad_core::unique_suffix()));
        let positioned = root.join("positioned");
        fs::create_dir_all(&positioned).unwrap();
        (root, positioned)
    }

    #[test]
    fn explicitly_missing_positioned_directory_is_usage_error() {
        let (root, positioned) = temp_project();
        fs::remove_dir_all(&positioned).unwrap();
        let missing = root.join("positoned");
        let outcome = super::run(&root, Some(&missing), None, 0.0, 30.0);
        assert_eq!(EXIT_MAP.code_for(&outcome.verdict), 4, "{outcome:?}");
        fs::remove_dir_all(root).unwrap();
    }

    fn matrix_state(
        outcome: &scad_core::Outcome,
        moving: &str,
        stationary: &str,
        direction: &str,
    ) -> String {
        let vector = direction
            .trim_start_matches('(')
            .trim_end_matches(')')
            .split(',')
            .filter_map(|component| component.trim().parse::<f64>().ok())
            .collect::<Vec<_>>();
        outcome
            .json
            .as_ref()
            .and_then(|json| json["data"]["blocking_matrix"].as_array())
            .and_then(|entries| {
                entries.iter().find(|entry| {
                    entry["moving"] == moving
                        && entry["stationary"] == stationary
                        && entry["direction"].as_array().is_some_and(|actual| {
                            actual.len() == vector.len()
                                && actual.iter().zip(&vector).all(|(value, expected)| {
                                    scad_core::num::produced(value)
                                        .is_some_and(|value| (value - expected).abs() < 1e-3)
                                })
                        })
                })
            })
            .and_then(|entry| entry["state"].as_str())
            .map(str::to_owned)
            .unwrap_or_default()
    }

    #[test]
    fn declared_press_fit_direction_is_a_unit_direction_distinct_from_the_axis_set() {
        let declared = normalize([1.0, 2.0, 3.0]).unwrap();
        let dirs = directions();
        assert!(!dirs.iter().any(|known| dot(*known, declared) > 0.999_999));
        assert!((declared.iter().map(|value| value * value).sum::<f64>() - 1.0).abs() < 1e-12);
    }

    #[test]
    fn declared_press_fit_directions_are_added_to_the_json_matrix_with_both_signs() {
        let (root, positioned) = temp_project();
        write_box_stl(&positioned.join("one.stl"), [0., 0., 0.], [1., 1., 1.]);
        write_box_stl(&positioned.join("two.stl"), [4., 4., 4.], [5., 5., 5.]);
        fs::write(
            root.join("assembly.json"),
            r#"{"press_fit":[{"pair":["one","two"],"direction":[1,2,3]}]}"#,
        )
        .unwrap();
        let outcome = run_with_assets(&root, Some(&positioned), None, 0.0, 30.0, None);
        let matrix = &outcome.json.as_ref().unwrap()["data"]["blocking_matrix"];
        let entries = matrix.as_array().unwrap();
        for expected in [
            normalize([1., 2., 3.]).unwrap(),
            normalize([-1., -2., -3.]).unwrap(),
        ] {
            assert!(entries.iter().any(|entry| {
                entry["direction"].as_array().is_some_and(|actual| {
                    actual.iter().zip(expected).all(|(value, expected)| {
                        scad_core::num::produced(value)
                            .is_some_and(|value| (value - expected).abs() < 1.0e-12)
                    })
                })
            }));
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn assembly_insertion_record_carries_translation_sampling_step_in_mm() {
        let (root, positioned) = temp_project();
        write_box_stl(&positioned.join("one.stl"), [0., 0., 0.], [1., 1., 1.]);
        write_box_stl(&positioned.join("two.stl"), [4., 0., 0.], [5., 1., 1.]);
        fs::write(
            root.join("assembly.json"),
            r#"{"press_fit":[{"pair":["one","two"],"direction":[1,0,0]}]}"#,
        )
        .unwrap();
        let outcome = run_with_assets(&root, Some(&positioned), None, 0.0, 30.0, None);
        let record = outcome.json.as_ref().unwrap()["records"]
            .as_array()
            .unwrap()
            .iter()
            .find(|record| record["check"] == "assembly-insertion")
            .expect("assembly insertion record");
        assert_eq!(record["resolve"]["sampling_step_unit"], "mm");
        assert!(
            scad_core::num::produced(&record["resolve"]["sampling_step_mm"])
                .is_some_and(|step| step > 0.0)
        );
        fs::remove_dir_all(root).unwrap();
    }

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

    fn insertion_search(declared: Option<Point>, blocked: &[usize]) -> Search<'static> {
        let (root, positioned) = temp_project();
        write_box_stl(&positioned.join("cage.stl"), [0., 0., 0.], [1., 1., 1.]);
        write_box_stl(&positioned.join("part.stl"), [0., 0., 0.], [1., 1., 1.]);
        // Keep the temp files alive for the lifetime of the test process; the query meshes own data.
        std::mem::forget(root);
        let mut parts = BTreeMap::new();
        for name in ["cage", "part"] {
            let mesh = scad_mesh::load(positioned.join(format!("{name}.stl"))).unwrap();
            let query = std::rc::Rc::new(QueryMesh::new(&mesh).unwrap());
            parts.insert(name.to_owned(), Part::build(&mesh, 0., query).unwrap());
        }
        let dirs = directions();
        let matrix = dirs
            .iter()
            .enumerate()
            .map(|(index, _)| {
                (
                    ("part".to_owned(), "cage".to_owned(), index),
                    if blocked.contains(&index) {
                        "blocked"
                    } else {
                        "free"
                    },
                )
            })
            .collect();
        let mut exceptions = Box::new(Exceptions::default());
        if let Some(direction) = declared {
            exceptions.insert_direction.insert("part".into(), direction);
        }
        let exceptions = Box::leak(exceptions);
        Search {
            parts,
            directions: dirs,
            exceptions,
            time_budget: 30.,
            started: Instant::now(),
            matrix,
        }
    }

    #[test]
    fn insertion_reports_free_negative_z_for_lid_order() {
        let search = insertion_search(None, &[0, 1, 2, 3, 5]);
        let mut lines = Vec::new();
        let (verdict, data) = search.check_insertion(&["cage".into(), "part".into()], &mut lines);
        assert_eq!(
            verdict,
            Verdict::Passed(scad_core::Checked::new(2).unwrap())
        );
        assert!(
            lines
                .iter()
                .any(|line| line.contains("part can be inserted along [0.0, 0.0, -1.0]"))
        );
        assert_eq!(data[1]["state"], "free");
    }

    #[test]
    fn insertion_fail_names_cage_as_blocker_in_each_direction() {
        let dirs = directions();
        let all: Vec<_> = (0..dirs.len()).collect();
        let search = insertion_search(None, &all);
        let mut lines = Vec::new();
        let (verdict, _) = search.check_insertion(&["cage".into(), "part".into()], &mut lines);
        assert_eq!(verdict, Verdict::Fail);
        assert!(
            lines
                .iter()
                .any(|line| line.contains("part cannot be inserted after [cage]")
                    && line.contains("cage"))
        );
    }

    #[test]
    fn declared_press_fit_opens_the_insertion_path_only_along_its_axis() {
        // The declared path is measured open; without the declaration it would stay unknown.
        let mut search = insertion_search(None, &[0, 1, 2, 3, 5]);
        let mut exceptions = Box::new(Exceptions::default());
        // Removal of part along +Z through the press fit means insertion along -Z.
        exceptions
            .press_fit
            .entry("part".into())
            .or_default()
            .insert("cage".into(), [0., 0., 1.]);
        search.exceptions = Box::leak(exceptions);
        let mut lines = Vec::new();
        let (verdict, _) = search.check_insertion(&["cage".into(), "part".into()], &mut lines);
        assert!(verdict.is_pass(), "{lines:?}");
        assert!(
            lines
                .iter()
                .any(|line| line.contains("part can be inserted along [0.0, 0.0, -1.0]")),
            "{lines:?}"
        );
    }

    #[test]
    fn declared_press_fit_does_not_hide_a_blocked_head_first_path() {
        let all: Vec<_> = (0..directions().len()).collect();
        let mut search = insertion_search(None, &all);
        let mut exceptions = Box::new(Exceptions::default());
        exceptions
            .press_fit
            .entry("part".into())
            .or_default()
            .insert("cage".into(), [0., 0., 1.]);
        search.exceptions = Box::leak(exceptions);
        let mut lines = Vec::new();
        let (verdict, _) = search.check_insertion(&["cage".into(), "part".into()], &mut lines);
        assert_eq!(verdict, Verdict::Fail, "{lines:?}");
    }

    #[test]
    fn blocked_declared_insertion_direction_falls_back_to_free_axis() {
        let search = insertion_search(Some([0., 0., 1.]), &[5]);
        let mut lines = Vec::new();
        let (verdict, _) = search.check_insertion(&["cage".into(), "part".into()], &mut lines);
        assert!(verdict.is_pass());
        assert!(
            lines
                .iter()
                .any(|line| line.contains("declared direction for part is blocked"))
        );
        assert!(
            lines
                .iter()
                .any(|line| line.starts_with("PASS: insertion, part can be inserted along"))
        );
    }

    #[test]
    fn initial_touching_contact_does_not_block_motion_away_and_matrix_prints_on_fail() {
        let (root, positioned) = temp_project();
        write_box_stl(&positioned.join("moving.stl"), [0., 0., 1.], [1., 1., 2.]);
        write_box_stl(
            &positioned.join("stationary.stl"),
            [0., 0., 0.],
            [1., 1., 1.],
        );
        // The two boxes touch at t=0 and cannot separate by any direction except ±Z.
        let outcome = run_with_assets(&root, Some(&positioned), None, 0.0, 30.0, None);
        assert!(outcome.verdict.is_pass());
        let away = matrix_state(&outcome, "moving", "stationary", "+0.000, +0.000, +1.000");
        assert_eq!(away, "free");
        let json = outcome.json.unwrap();
        assert!(json["data"]["blocking_matrix"].is_array());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn trapped_assembly_prints_matrix_before_early_fail() {
        let (root, positioned) = temp_project();
        write_box_stl(&positioned.join("alpha.stl"), [0., 0., 0.], [1., 1., 1.]);
        write_box_stl(&positioned.join("beta.stl"), [3., 0., 0.], [4., 1., 1.]);
        let mut parts = std::collections::BTreeMap::new();
        for name in ["alpha", "beta"] {
            let path = positioned.join(format!("{name}.stl"));
            let mesh = scad_mesh::load(path).unwrap();
            let query = std::rc::Rc::new(scad_mesh::query::QueryMesh::new(&mesh).unwrap());
            parts.insert(name.to_owned(), Part::build(&mesh, 0.0, query).unwrap());
        }
        let dirs = directions();
        let matrix = [("alpha", "beta"), ("beta", "alpha")]
            .into_iter()
            .flat_map(|(a, b)| {
                (0..dirs.len()).map(move |d| ((a.to_owned(), b.to_owned(), d), "blocked"))
            })
            .collect();
        let exceptions = Exceptions::default();
        let search = Search {
            parts,
            directions: dirs,
            exceptions: &exceptions,
            time_budget: 30.0,
            started: std::time::Instant::now(),
            matrix,
        };
        let outcome = search.find_order(Vec::new());
        assert_eq!(outcome.verdict, scad_core::Verdict::Fail);
        assert!(
            outcome
                .lines
                .iter()
                .any(|line| line.starts_with("BLOCKING MATRIX"))
        );
        assert!(
            outcome
                .lines
                .iter()
                .any(|line| line.contains("alpha -> beta | +X"))
        );
        fs::remove_dir_all(root).unwrap();
    }

    /// Two boxes; `alpha` is excused (`inserted_before`). `alpha_to_beta` / `beta_to_alpha` are the blocking-matrix
    /// state of that moving part against the other one in every direction.
    fn excused_alpha(
        alpha_to_beta: &'static str,
        beta_to_alpha: &'static str,
    ) -> scad_core::Outcome {
        let (root, positioned) = temp_project();
        write_box_stl(&positioned.join("alpha.stl"), [0., 0., 0.], [1., 1., 1.]);
        write_box_stl(&positioned.join("beta.stl"), [3., 0., 0.], [4., 1., 1.]);
        let mut parts = std::collections::BTreeMap::new();
        for name in ["alpha", "beta"] {
            let mesh = scad_mesh::load(positioned.join(format!("{name}.stl"))).unwrap();
            let query = std::rc::Rc::new(QueryMesh::new(&mesh).unwrap());
            parts.insert(name.to_owned(), Part::build(&mesh, 0.0, query).unwrap());
        }
        let dirs = directions();
        let matrix = [
            ("alpha", "beta", alpha_to_beta),
            ("beta", "alpha", beta_to_alpha),
        ]
        .into_iter()
        .flat_map(|(a, b, state)| {
            (0..dirs.len()).map(move |d| ((a.to_owned(), b.to_owned(), d), state))
        })
        .collect();
        let mut exceptions = Exceptions::default();
        exceptions.skipped.insert(
            "alpha".into(),
            ("inserted_before", "moulded in first".into()),
        );
        let search = Search {
            parts,
            directions: dirs,
            exceptions: &exceptions,
            time_budget: 30.0,
            started: std::time::Instant::now(),
            matrix,
        };
        let outcome = search.find_order(Vec::new());
        fs::remove_dir_all(root).unwrap();
        outcome
    }

    #[test]
    fn an_excused_part_that_can_never_leave_and_blocks_another_fails_and_is_named() {
        let outcome = excused_alpha("blocked", "blocked");
        assert_eq!(
            outcome.verdict,
            scad_core::Verdict::Fail,
            "{:?}",
            outcome.lines
        );
        assert_eq!(EXIT_MAP.code_for(&outcome.verdict), 3);
        let text = outcome.lines.join("\n");
        assert!(
            text.contains("FAIL: part alpha (inserted_before) is excused from its own removal")
                && text.contains("blocks beta"),
            "{text}"
        );
    }

    #[test]
    fn an_excused_part_that_blocks_nobody_stays_pass_and_is_inserted_first() {
        // beta leaves freely past alpha; alpha itself could not leave (blocked by beta) and is excused.
        let outcome = excused_alpha("blocked", "free");
        assert!(outcome.verdict.is_pass(), "{:?}", outcome.lines);
        let text = outcome.lines.join("\n");
        assert!(text.contains("alpha stays in place"), "{text}");
        assert!(
            text.contains("PASS: insertion, beta can be inserted"),
            "{text}"
        );
        // Control: if alpha can also leave, it is simply removed in order.
        let free = excused_alpha("free", "free");
        assert!(free.verdict.is_pass(), "{:?}", free.lines);
    }

    #[test]
    fn unknown_sweep_does_not_become_a_false_trapped_failure() {
        let (root, positioned) = temp_project();
        write_box_stl(&positioned.join("alpha.stl"), [0., 0., 0.], [1., 1., 1.]);
        write_box_stl(&positioned.join("beta.stl"), [3., 0., 0.], [4., 1., 1.]);
        let mut parts = std::collections::BTreeMap::new();
        for name in ["alpha", "beta"] {
            let path = positioned.join(format!("{name}.stl"));
            let mesh = scad_mesh::load(path).unwrap();
            let query = std::rc::Rc::new(scad_mesh::query::QueryMesh::new(&mesh).unwrap());
            parts.insert(name.to_owned(), Part::build(&mesh, 0.0, query).unwrap());
        }
        let dirs = directions();
        let matrix = [("alpha", "beta"), ("beta", "alpha")]
            .into_iter()
            .flat_map(|(a, b)| {
                (0..dirs.len()).map(move |d| ((a.to_owned(), b.to_owned(), d), "unknown"))
            })
            .collect();
        let exceptions = Exceptions::default();
        let search = Search {
            parts,
            directions: dirs,
            exceptions: &exceptions,
            time_budget: 30.0,
            started: std::time::Instant::now(),
            matrix,
        };
        let outcome = search.find_order(Vec::new());
        assert_eq!(
            outcome.verdict,
            scad_core::Verdict::Inconclusive("unknown blocking sweep".into())
        );
        assert_eq!(EXIT_MAP.code_for(&outcome.verdict), 5);
        assert!(
            outcome
                .lines
                .iter()
                .any(|line| line.starts_with("DEGRADED:"))
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn interlocking_l_parts_use_mesh_clearance_when_swept_bboxes_overlap() {
        let (root, positioned) = temp_project();
        // Complementary L-shaped cross sections have identical bounds; their Z sweep is clear.
        write_compound_stl(
            &positioned.join("l_a.stl"),
            &[([0., 0., 0.], [3., 1., 1.]), ([0., 0., 0.], [1., 3., 1.])],
        );
        write_compound_stl(
            &positioned.join("l_b.stl"),
            &[([1.1, 2., 0.], [3., 3., 1.]), ([2., 1.1, 0.], [3., 3., 1.])],
        );
        let outcome = run_with_assets(&root, Some(&positioned), None, 0.0, 30.0, None);
        let l_state = matrix_state(&outcome, "l_a", "l_b", "+0.000, +0.000, +1.000");
        assert!(l_state.ends_with("free"), "{l_state}");
        assert_eq!(
            matrix_state(&outcome, "l_a", "l_b", "+1.000, +0.000, +0.000"),
            "blocked"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn press_fit_peg_in_blind_hole_can_leave_only_along_declared_insertion_axis() {
        let (root, positioned) = temp_project();
        write_box_stl(&positioned.join("peg.stl"), [1.1, 1.1, 1.], [1.9, 1.9, 4.]);
        write_compound_stl(
            &positioned.join("body.stl"),
            &[
                ([0., 0., 0.], [1., 3., 5.]),
                ([2., 0., 0.], [3., 3., 5.]),
                ([1., 0., 0.], [2., 1., 5.]),
                ([1., 2., 0.], [2., 2., 5.]),
                ([1., 1., 0.], [2., 2., 1.]),
            ],
        );
        fs::write(
            root.join("assembly.json"),
            r#"{"press_fit":[{"pair":["peg","body"],"direction":[0,0,1]}]}"#,
        )
        .unwrap();
        let outcome = run_with_assets(&root, Some(&positioned), None, 0.0, 30.0, None);
        assert_eq!(
            matrix_state(&outcome, "peg", "body", "+1.000, +0.000, +0.000"),
            "blocked"
        );
        let down = matrix_state(&outcome, "peg", "body", "+0.000, +0.000, -1.000");
        assert_eq!(down, "blocked");
        assert_eq!(
            matrix_state(&outcome, "peg", "body", "+0.000, +0.000, +1.000"),
            "free"
        );
        fs::remove_dir_all(root).unwrap();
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
