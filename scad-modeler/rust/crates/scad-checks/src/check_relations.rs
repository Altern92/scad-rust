use scad_core::model::{Model, ResolveError};
use scad_core::record::{EvidenceClass, Judged, Record};
use scad_core::units::{Angle, Length};
use scad_core::{ExitMap, Outcome, Verdict, num};
use scad_mesh::{
    Mesh, Point,
    query::{QueryMesh, QueryPose},
    sampling::sample_surface_seed_zero,
};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    path::{Path, PathBuf},
};

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[
        ("none", 2),
        ("coaxial-data-missing", 5),
        ("record-inconclusive", 5),
    ],
};
const SEL_DEG: f64 = 15.0;
const TIE_MM: f64 = 0.01;
const TIE_AREA: f64 = 0.99;
const PAR_DEG: f64 = 0.5;

#[derive(Clone, Copy, Debug)]
struct V([f64; 3]);
impl V {
    fn add(self, b: V) -> V {
        V([self.0[0] + b.0[0], self.0[1] + b.0[1], self.0[2] + b.0[2]])
    }
    fn sub(self, b: V) -> V {
        V([self.0[0] - b.0[0], self.0[1] - b.0[1], self.0[2] - b.0[2]])
    }
    fn mul(self, s: f64) -> V {
        V([self.0[0] * s, self.0[1] * s, self.0[2] * s])
    }
    fn dot(self, b: V) -> f64 {
        self.0[0] * b.0[0] + self.0[1] * b.0[1] + self.0[2] * b.0[2]
    }
    fn cross(self, b: V) -> V {
        V([
            self.0[1] * b.0[2] - self.0[2] * b.0[1],
            self.0[2] * b.0[0] - self.0[0] * b.0[2],
            self.0[0] * b.0[1] - self.0[1] * b.0[0],
        ])
    }
    fn norm(self) -> f64 {
        self.dot(self).sqrt()
    }
    fn unit(self, what: &str) -> Result<V, String> {
        let n = self.norm();
        if !n.is_finite() || n < 1e-9 {
            Err(format!("{what} is a zero vector"))
        } else {
            Ok(self.mul(1.0 / n))
        }
    }
    fn from(p: Point) -> V {
        V(p)
    }
}
fn angle(a: V, b: V) -> f64 {
    a.dot(b).abs().clamp(0.0, 1.0).acos().to_degrees()
}
fn fmt(v: f64) -> String {
    if v == 0.0 { "0".into() } else { format!("{v}") }
}
fn usage(message: String) -> Outcome {
    Outcome::new(Verdict::Usage(message.clone()), Vec::new()).with_stderr(vec![message])
}

fn vec3(v: &Value, what: &str) -> Result<V, String> {
    num::finite_array::<3>(v, what)
        .map(V)
        .map_err(|e| format!("{what} must be [x, y, z]: {e}"))
}
fn number(rel: &Value, key: &str, default: f64) -> Result<f64, String> {
    // Every number read here is a tolerance: finite and >= 0.
    match rel.get(key) {
        None => Ok(default),
        Some(v) => num::finite(v, key).and_then(|x| num::nonneg(x, key)),
    }
}
/// A distance tolerance in mm (default 0.05).
fn length(rel: &Value, key: &str) -> Result<Length, String> {
    Length::new(number(rel, key, 0.05)?)
}
fn parse_parts(rel: &Value) -> Result<[String; 2], String> {
    let typ = rel.get("type").and_then(Value::as_str).unwrap_or("None");
    let p = rel
        .get("parts")
        .and_then(Value::as_array)
        .filter(|p| p.len() == 2)
        .ok_or_else(|| format!("{typ}: parts must name two positioned parts"))?;
    let a = p[0]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("{typ}: parts must name two positioned parts"))?;
    let b = p[1]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("{typ}: parts must name two positioned parts"))?;
    Ok([a.to_owned(), b.to_owned()])
}
fn mesh(
    name: &str,
    model: &Model,
    pos: Option<&Path>,
    cache: &mut HashMap<String, Mesh>,
) -> Result<Mesh, String> {
    // pos is the scanned build/positioned directory; None when this run passed its STLs.
    let instance = model.resolve(name).map_err(|error| match (error, pos) {
        (ResolveError::Missing(_), None) => {
            format!("no positioned part '{name}' produced by this run")
        }
        (ResolveError::Missing(_), Some(pos)) => format!(
            "no positioned part '{name}' ({}; run validate_scad.sh --all)",
            pos.join(format!("{name}.stl")).display()
        ),
        (error, _) => error.to_string(),
    })?;
    if let Some(m) = cache.get(&instance.id.0) {
        return Ok(m.clone());
    }
    let path = &instance.stl;
    let m = scad_mesh::load(path).map_err(|e| format!("cannot load {}: {e}", path.display()))?;
    cache.insert(instance.id.0.clone(), m.clone());
    Ok(m)
}
#[derive(Clone)]
struct Face {
    n: V,
    c: V,
    area: f64,
}
#[allow(clippy::iter_over_hash_type)]
fn face_features(m: &Mesh) -> Vec<Face> {
    let mut normals = Vec::with_capacity(m.faces.len());
    let mut centers = Vec::with_capacity(m.faces.len());
    let mut areas = Vec::with_capacity(m.faces.len());
    for f in &m.faces {
        let a = V::from(m.vertices[f[0] as usize]);
        let b = V::from(m.vertices[f[1] as usize]);
        let c = V::from(m.vertices[f[2] as usize]);
        let cr = b.sub(a).cross(c.sub(a));
        let area = cr.norm() / 2.0;
        normals.push(cr.unit("face normal").unwrap_or(V([0.0; 3])));
        centers.push(a.add(b).add(c).mul(1.0 / 3.0));
        areas.push(area);
    }
    let mut edge: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (i, f) in m.faces.iter().enumerate() {
        for k in 0..3 {
            let a = f[k];
            let b = f[(k + 1) % 3];
            edge.entry((a.min(b), a.max(b))).or_default().push(i)
        }
    }
    let mut adj = vec![Vec::new(); m.faces.len()];
    for ids in edge.values() {
        for &a in ids {
            for &b in ids {
                if a != b {
                    adj[a].push(b)
                }
            }
        }
    }
    let mut seen = vec![false; m.faces.len()];
    let mut out = Vec::new();
    for i in 0..m.faces.len() {
        if seen[i] || areas[i] == 0.0 {
            continue;
        }
        seen[i] = true;
        let mut q = VecDeque::from([i]);
        let mut group = Vec::new();
        while let Some(a) = q.pop_front() {
            group.push(a);
            for &b in &adj[a] {
                if !seen[b]
                    && angle(normals[a], normals[b]) <= PAR_DEG
                    && normals[a].dot(centers[b].sub(centers[a])).abs() <= 1e-5
                {
                    seen[b] = true;
                    q.push_back(b)
                }
            }
        }
        let area = group.iter().map(|&j| areas[j]).sum::<f64>();
        let n = normals[i];
        let c = group
            .iter()
            .fold(V([0.0; 3]), |s, &j| s.add(centers[j].mul(areas[j])))
            .mul(1.0 / area);
        out.push(Face { n, c, area });
    }
    out
}

/// Existing relation face segmentation exposed for stable engineering model features.
pub(crate) fn discovered_planar_faces(mesh: &Mesh) -> Vec<([f64; 3], [f64; 3])> {
    face_features(mesh)
        .into_iter()
        .map(|face| (face.c.0, face.n.0))
        .collect()
}
fn pick_face(m: &Mesh, name: &str, normal: Option<V>) -> Result<Face, String> {
    let fs = face_features(m);
    if fs.is_empty() {
        return Err(format!("{name}: no flat face"));
    }
    let (best, rivals, what) = if let Some(raw) = normal {
        let n = raw.unit(&format!("{name}: normal"))?;
        let cand: Vec<usize> = fs
            .iter()
            .enumerate()
            .filter(|(_, f)| f.n.dot(n).clamp(-1.0, 1.0).acos().to_degrees() <= SEL_DEG)
            .map(|(i, _)| i)
            .collect();
        if cand.is_empty() {
            return Err(format!(
                "{name}: no flat face within 15 deg of normal {:?}",
                raw.0
            ));
        }
        let i = *cand
            .iter()
            .max_by(|&&a, &&b| fs[a].c.dot(n).total_cmp(&fs[b].c.dot(n)))
            .unwrap_or(&cand[0]);
        let rivals: Vec<usize> = cand
            .into_iter()
            .filter(|&j| j != i && fs[j].c.dot(n) >= fs[i].c.dot(n) - TIE_MM)
            .collect();
        (i, rivals, format!("outermost face along {:?}", raw.0))
    } else {
        let i = (0..fs.len())
            .max_by(|&a, &b| fs[a].area.total_cmp(&fs[b].area))
            .unwrap_or(0);
        let rivals = (0..fs.len())
            .filter(|&j| j != i && fs[j].area >= TIE_AREA * fs[i].area)
            .collect();
        (i, rivals, "largest flat face".to_owned())
    };
    if rivals.iter().any(|&j| angle(fs[j].n, fs[best].n) > PAR_DEG) {
        return Err(format!(
            "{name}: {what} is ambiguous (two non-parallel faces tie) -- pick it with a normal"
        ));
    }
    Ok(fs[best].clone())
}
fn linsolve3(mut a: [[f64; 4]; 3]) -> Option<[f64; 3]> {
    for i in 0..3 {
        let mut p = i;
        for j in i + 1..3 {
            if a[j][i].abs() > a[p][i].abs() {
                p = j
            }
        }
        if a[p][i].abs() < 1e-12 {
            return None;
        }
        a.swap(i, p);
        let d = a[i][i];
        for entry in &mut a[i][i..] {
            *entry /= d;
        }
        for j in 0..3 {
            if j != i {
                let d = a[j][i];
                for k in i..4 {
                    a[j][k] -= d * a[i][k]
                }
            }
        }
    }
    Some([a[0][3], a[1][3], a[2][3]])
}
fn smallest_eigenvector(mut a: [[f64; 3]; 3]) -> V {
    let mut v = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..32 {
        let mut p = 0;
        let mut q = 1;
        for (i, j) in [(0, 1), (0, 2), (1, 2)] {
            if a[i][j].abs() > a[p][q].abs() {
                p = i;
                q = j
            }
        }
        if a[p][q].abs() < 1e-12 {
            break;
        }
        let phi = 0.5 * (2.0 * a[p][q]).atan2(a[q][q] - a[p][p]);
        let (c, s) = (phi.cos(), phi.sin());
        let app = c * c * a[p][p] - 2.0 * s * c * a[p][q] + s * s * a[q][q];
        let aqq = s * s * a[p][p] + 2.0 * s * c * a[p][q] + c * c * a[q][q];
        for k in 0..3 {
            if k != p && k != q {
                let x = a[k][p];
                let y = a[k][q];
                a[k][p] = c * x - s * y;
                a[p][k] = a[k][p];
                a[k][q] = s * x + c * y;
                a[q][k] = a[k][q]
            }
        }
        a[p][p] = app;
        a[q][q] = aqq;
        a[p][q] = 0.0;
        a[q][p] = 0.0;
        for row in &mut v {
            let x = row[p];
            let y = row[q];
            row[p] = c * x - s * y;
            row[q] = s * x + c * y
        }
    }
    let i = (0..3)
        .min_by(|&x, &y| a[x][x].total_cmp(&a[y][y]))
        .unwrap_or(2);
    V([v[0][i], v[1][i], v[2][i]])
        .unit("axis")
        .unwrap_or(V([0.0, 0.0, 1.0]))
}
#[derive(Clone)]
struct Cylinder {
    axis: V,
    point: V,
    points: Vec<V>,
}
#[allow(clippy::cast_possible_truncation, clippy::iter_over_hash_type)]
fn cylinder_features(
    m: &Mesh,
    name: &str,
    axis_input: &Value,
    near_input: Option<&Value>,
) -> Result<Cylinder, String> {
    let axis = vec3(axis_input, "axis")?;
    let near = near_input.map(|value| vec3(value, "near")).transpose()?;
    let vector_repr = |input: &Value| {
        let values = input.as_array().into_iter().flatten().map(Value::to_string);
        format!("[{}]", values.collect::<Vec<_>>().join(", "))
    };
    let d = axis.unit("axis")?;
    let mut normals = Vec::new();
    let mut sel = Vec::new();
    for f in &m.faces {
        let a = V::from(m.vertices[f[0] as usize]);
        let b = V::from(m.vertices[f[1] as usize]);
        let c = V::from(m.vertices[f[2] as usize]);
        let cr = b.sub(a).cross(c.sub(a));
        let n = cr.unit("face normal").unwrap_or(V([0.0; 3]));
        normals.push(n);
        if n.dot(d).abs() < SEL_DEG.to_radians().sin() {
            sel.push(true)
        } else {
            sel.push(false)
        }
    }
    let mut edges: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (i, f) in m.faces.iter().enumerate() {
        for k in 0..3 {
            let a = f[k];
            let b = f[(k + 1) % 3];
            edges.entry((a.min(b), a.max(b))).or_default().push(i)
        }
    }
    let mut adj = vec![Vec::new(); m.faces.len()];
    for ids in edges.values() {
        for &a in ids {
            for &b in ids {
                if a != b {
                    adj[a].push(b)
                }
            }
        }
    }
    let mut seen = vec![false; m.faces.len()];
    let mut found = Vec::new();
    for i in 0..m.faces.len() {
        if !sel[i] || seen[i] {
            continue;
        }
        let mut q = VecDeque::from([i]);
        seen[i] = true;
        let mut comp = Vec::new();
        while let Some(a) = q.pop_front() {
            comp.push(a);
            for &b in &adj[a] {
                if sel[b] && !seen[b] {
                    seen[b] = true;
                    q.push_back(b)
                }
            }
        }
        let pts: Vec<V> = comp
            .iter()
            .flat_map(|&j| m.faces[j].iter().map(|&k| V::from(m.vertices[k as usize])))
            .collect();
        let mut cov = [[0.0; 3]; 3];
        for &j in &comp {
            let a = normals[j];
            for r in 0..3 {
                for c in 0..3 {
                    cov[r][c] += a.0[r] * a.0[c]
                }
            }
        }
        let mut a = smallest_eigenvector(cov);
        if a.dot(d) < 0.0 {
            a = a.mul(-1.0)
        }
        let helper = if a.0[0].abs() < 0.9 {
            V([1.0, 0.0, 0.0])
        } else {
            V([0.0, 1.0, 0.0])
        };
        let u = a.cross(helper).unit("cylinder basis")?;
        let v = a.cross(u);
        let xy: Vec<[f64; 2]> = pts.iter().map(|p| [p.dot(u), p.dot(v)]).collect();
        let mut uniq = HashSet::new();
        for p in &xy {
            uniq.insert([
                (p[0] * 1000.0).round() as i64,
                (p[1] * 1000.0).round() as i64,
            ]);
        }
        if uniq.len() < 12 {
            continue;
        }
        let mut mat = [[0.0; 4]; 3];
        for p in &xy {
            let row = [2.0 * p[0], 2.0 * p[1], 1.0];
            let rhs = p[0] * p[0] + p[1] * p[1];
            for r in 0..3 {
                for c in 0..3 {
                    mat[r][c] += row[r] * row[c]
                }
                mat[r][3] += row[r] * rhs
            }
        }
        let Some(sol) = linsolve3(mat) else { continue };
        let radius = (sol[2] + sol[0] * sol[0] + sol[1] * sol[1]).sqrt();
        if !radius.is_finite() || radius <= 0.0 {
            continue;
        }
        let rms = (xy
            .iter()
            .map(|p| ((p[0] - sol[0]).hypot(p[1] - sol[1]) - radius).powi(2))
            .sum::<f64>()
            / xy.len() as f64)
            .sqrt();
        if rms > 0.01 * radius {
            continue;
        }
        let mean = pts.iter().map(|p| p.dot(a)).sum::<f64>() / pts.len() as f64;
        let point = u.mul(sol[0]).add(v.mul(sol[1])).add(a.mul(mean));
        found.push(Cylinder {
            axis: a,
            point,
            points: pts,
        });
    }
    if found.is_empty() {
        return Err(format!(
            "{name}: no cylindrical face around axis {}",
            vector_repr(axis_input)
        ));
    }
    if found.len() > 1 {
        let Some(p) = near else {
            return Err(format!(
                "{name}: {} cylindrical faces around axis {} -- add \"near\": [x, y, z]",
                found.len(),
                vector_repr(axis_input)
            ));
        };
        let mut ds: Vec<(f64, usize)> = found
            .iter()
            .enumerate()
            .map(|(i, f)| {
                (
                    f.points
                        .iter()
                        .map(|x| x.sub(p).norm())
                        .fold(f64::INFINITY, f64::min),
                    i,
                )
            })
            .collect();
        ds.sort_by(|a, b| a.0.total_cmp(&b.0));
        if ds[1].0 - ds[0].0 < TIE_MM {
            return Err(format!(
                "{name}: two cylindrical faces equally near {}",
                near_input.map(vector_repr).unwrap_or_default()
            ));
        }
        return Ok(found.swap_remove(ds[0].1));
    }
    Ok(found.remove(0))
}
fn off_line(p: V, c: V, a: V) -> f64 {
    p.sub(c).cross(a).norm()
}
fn directed_deviation(source: &Mesh, target: &Mesh) -> Result<f64, String> {
    let target = QueryMesh::new(target).map_err(|error| error.to_string())?;
    let points = sample_surface_seed_zero(source, 1000);
    if points.is_empty() {
        return Err("cannot sample empty surface".into());
    }
    let mut worst = 0.0_f64;
    for point in points {
        let closest = target
            .closest_point(&QueryPose::IDENTITY, point, false, None)
            .map_err(|error| error.to_string())?
            .ok_or("no closest surface point")?;
        worst = worst.max(V::from(point).sub(V::from(closest.point)).norm());
    }
    Ok(worst)
}

fn check(
    rel: &Value,
    cache: &mut HashMap<String, Mesh>,
    model: &Model,
    pos: Option<&Path>,
) -> Result<(String, String, Vec<String>), String> {
    let typ = rel.get("type").and_then(Value::as_str).ok_or_else(|| {
        "unknown relation type None (coaxial, coplanar, parallel, perpendicular, symmetric)"
            .to_owned()
    })?;
    let parts = parse_parts(rel)?;
    let ma = mesh(&parts[0], model, pos, cache)?;
    let mb = mesh(&parts[1], model, pos, cache)?;
    let tag = format!("{typ} {} ~ {}", parts[0], parts[1]);
    let adeg = Angle::new(num::in_range(
        number(rel, "angle_deg", 0.5)?,
        "angle_deg",
        0.0,
        90.0,
    )?)?
    .get();
    if ["coplanar", "parallel", "perpendicular"].contains(&typ) {
        let ns = rel.get("normals");
        if typ == "coplanar"
            && ns
                .and_then(Value::as_array)
                .is_none_or(|a| a.len() != 2 || a[0].is_null() || a[1].is_null())
        {
            return Err(format!(
                "{tag}: coplanar needs \"normals\": [nA, nB] (which face of each part)"
            ));
        }
        let ns = match ns {
            None if typ != "coplanar" => vec![Value::Null, Value::Null],
            Some(v) => v
                .as_array()
                .filter(|a| a.len() == 2)
                .cloned()
                .ok_or_else(|| format!("{tag}: normals must be [nA, nB] (null = largest face)"))?,
            None => {
                return Err(format!(
                    "{tag}: normals must be [nA, nB] (null = largest face)"
                ));
            }
        };
        let na = if ns[0].is_null() {
            None
        } else {
            Some(vec3(&ns[0], "normal")?)
        };
        let nb = if ns[1].is_null() {
            None
        } else {
            Some(vec3(&ns[1], "normal")?)
        };
        let fa = pick_face(&ma, &parts[0], na)?;
        let fb = pick_face(&mb, &parts[1], nb)?;
        let ang = angle(fa.n, fb.n);
        if typ == "coplanar" {
            let tol = length(rel, "tol_mm")?.get();
            let off =
                fb.c.sub(fa.c)
                    .dot(fa.n)
                    .abs()
                    .max(fa.c.sub(fb.c).dot(fb.n).abs());
            let head = format!(
                "angle {ang:.2} deg, offset {off:.3} mm (tol {} deg, {} mm)",
                fmt(adeg),
                fmt(tol)
            );
            let mut out = Vec::new();
            if ang > adeg {
                out.push(format!("faces {ang:.2} deg apart > {} -- Hint: one part is tilted; fix its rotate() in assembly.scad",fmt(adeg)))
            }
            if off > tol {
                out.push(format!("offset {off:.3} > {} mm -- the faces are not flush -- Hint: move {} {:.3} mm along the normal or change the seat depth (pocket, lid thickness) so they meet",fmt(tol),parts[1],off))
            }
            return Ok((tag, head, out));
        }
        let dev = if typ == "parallel" { ang } else { 90.0 - ang };
        let head = format!("angle {ang:.2} deg (tol {} deg)", fmt(adeg));
        let out = if dev > adeg {
            vec![format!(
                "{dev:.2} deg off {typ} -- Hint: square the part's rotate() in assembly.scad, or pick the intended faces with \"normals\" if the largest face is the wrong one"
            )]
        } else {
            Vec::new()
        };
        return Ok((tag, head, out));
    }
    if typ == "coaxial" {
        let ax = rel.get("axis").ok_or_else(|| {
            format!("{tag}: coaxial needs \"axis\": [x, y, z] (nominal direction of the bore/peg)")
        })?;
        let near = rel.get("near");
        let ca = cylinder_features(&ma, &parts[0], ax, near)?;
        let cb = cylinder_features(&mb, &parts[1], ax, near)?;
        let tol = length(rel, "offset_mm")?.get();
        let ang = angle(ca.axis, cb.axis);
        let off = off_line(cb.point, ca.point, ca.axis).max(off_line(ca.point, cb.point, cb.axis));
        let head = format!(
            "angle {ang:.2} deg, offset {off:.3} mm (tol {} deg, {} mm)",
            fmt(adeg),
            fmt(tol)
        );
        let mut out = Vec::new();
        if ang > adeg {
            out.push(format!(
                "axes {ang:.2} deg apart > {} -- Hint: the bore or peg is tilted; fix its rotate()",
                fmt(adeg)
            ))
        }
        if off > tol {
            out.push(format!("axes {off:.3} mm apart > {} -- Hint: move {} onto the axis of {} (same translate() source for both, e.g. one shared position in params.scad)",fmt(tol),parts[1],parts[0]))
        }
        return Ok((tag, head, out));
    }
    if typ == "symmetric" {
        let missing = format!(
            "{tag}: symmetric needs \"plane\": {{\"point\": [x,y,z], \"normal\": [x,y,z]}}"
        );
        let pl = rel
            .get("plane")
            .and_then(Value::as_object)
            .ok_or_else(|| missing.clone())?;
        let p = vec3(
            pl.get("point").ok_or_else(|| missing.clone())?,
            "plane point",
        )?;
        let n = vec3(
            pl.get("normal").ok_or_else(|| missing.clone())?,
            "plane normal",
        )?
        .unit("plane normal")?;
        let mut mir = ma.clone();
        for v in &mut mir.vertices {
            let x = V::from(*v);
            *v = x.sub(n.mul(2.0 * x.sub(p).dot(n))).0;
        }
        let dev = directed_deviation(&mir, &mb)?.max(directed_deviation(&mb, &mir)?);
        let tol = length(rel, "tol_mm")?.get();
        let head = format!("deviation {dev:.3} mm (tol {} mm)", fmt(tol));
        let out = if dev > tol {
            vec![format!(
                "{} is not {} mirrored (worst point {dev:.3} mm off) -- Hint: make {} with mirror() of {} about the declared plane, not a copy or a translate()",
                parts[1], parts[0], parts[1], parts[0]
            )]
        } else {
            Vec::new()
        };
        return Ok((tag, head, out));
    }
    Err(format!(
        "unknown relation type {typ:?} (coaxial, coplanar, parallel, perpendicular, symmetric)"
    ))
}

pub fn run(project_dir: &Path, relations_path: &Path) -> Outcome {
    run_positioned(project_dir, relations_path, None)
}

pub(crate) fn run_positioned(
    project_dir: &Path,
    relations_path: &Path,
    paths: Option<&[PathBuf]>,
) -> Outcome {
    let model = crate::model::instances(project_dir, paths);
    run_positioned_with_model(project_dir, relations_path, paths, &model)
}

pub(crate) fn run_positioned_with_model(
    project_dir: &Path,
    relations_path: &Path,
    paths: Option<&[PathBuf]>,
    model: &scad_core::model::Model,
) -> Outcome {
    let path = if relations_path.is_absolute() {
        relations_path.to_owned()
    } else {
        project_dir.join(relations_path)
    };
    if !path.is_file() {
        return Outcome::new(
            Verdict::NotApplicable("none".into()),
            vec!["SKIP relations: no relations.json (no relation between parts declared)".into()],
        );
    }
    let text = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) => return usage(format!("ERROR: {}: {e}", path.display())),
    };
    let root: Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => return usage(format!("ERROR: {}: {e}", path.display())),
    };
    let empty = Vec::new();
    let relations = root
        .get("relations")
        .filter(|value| !value.is_null())
        .unwrap_or(&Value::Null);
    let rels = if relations.is_null() && root.is_object() {
        &empty
    } else if let Some(rels) = relations.as_array() {
        rels
    } else {
        return usage(format!(
            "ERROR: {}: relations must be an array",
            path.display()
        ));
    };
    if rels.is_empty() {
        return Outcome::new(
            Verdict::NotApplicable("none".into()),
            vec!["SKIP relations: relations.json declares no relations".into()],
        );
    }
    if paths.is_some_and(<[PathBuf]>::is_empty) {
        return Outcome::new(
            Verdict::Degraded("positioned meshes".into()),
            vec!["INCONCLUSIVE relations: this run produced no positioned STLs".into()],
        );
    }
    let pos = project_dir.join("build").join("positioned");
    let pos = paths.is_none().then_some(pos.as_path());
    let mut cache = HashMap::new();
    let mut lines = Vec::new();
    let mut failures = 0;
    let mut judged_relations = 0usize;
    for rel in rels {
        judged_relations = judged_relations.saturating_add(1);
        match check(rel, &mut cache, model, pos) {
            Ok((tag, head, out)) => {
                lines.push(format!(
                    "{} {tag}: {head}",
                    if out.is_empty() { "OK  " } else { "FAIL" }
                ));
                for s in &out {
                    lines.push(format!("       {s}"))
                }
                failures += usize::from(!out.is_empty())
            }
            Err(e) => {
                let error = format!("ERROR: {}: {e}", path.display());
                return Outcome::new(Verdict::Usage(error.clone()), lines).with_stderr(vec![error]);
            }
        }
    }
    lines.push(format!(
        "RELATIONS: {} relation(s), {failures} failure(s)",
        rels.len()
    ));
    Outcome::new(
        if failures == 0 {
            if rels.is_empty() {
                Verdict::Done
            } else {
                judged_pass(judged_relations)
            }
        } else {
            Verdict::Fail
        },
        lines,
    )
}

/// Evaluate coaxial checks declared on joints. The tolerances are joint limits (and therefore
/// protected by check-limits), while scad_tests.json only selects the resulting joint record.
#[allow(dead_code)]
pub(crate) fn run_coaxial_positioned(project: &Path, paths: Option<&[PathBuf]>) -> Outcome {
    let model = crate::model::instances(project, paths);
    run_coaxial_positioned_with_model(project, paths, &model)
}

pub(crate) fn run_coaxial_positioned_with_model(
    project: &Path,
    paths: Option<&[PathBuf]>,
    model: &scad_core::model::Model,
) -> Outcome {
    let joints_path = project.join("joints.json");
    if !joints_path.is_file() {
        return Outcome::new(Verdict::NotApplicable("none".into()), Vec::new());
    }
    let text = match fs::read_to_string(&joints_path) {
        Ok(text) => text,
        Err(error) => return usage(format!("ERROR: {}: {error}", joints_path.display())),
    };
    let root: Value = match serde_json::from_str(&text) {
        Ok(root) => root,
        Err(error) => return usage(format!("ERROR: {}: {error}", joints_path.display())),
    };
    let contacts = root
        .get("contacts")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let contacts: Vec<_> = contacts
        .into_iter()
        .filter(|joint| joint.get("coaxial").is_some())
        .collect();
    let judged_contact_count = contacts.len();
    if contacts.is_empty() {
        return Outcome::new(Verdict::NotApplicable("none".into()), Vec::new());
    }
    let pos = project.join("build").join("positioned");
    let pos = paths.is_none().then_some(pos.as_path());
    let mut cache = HashMap::new();
    let mut records = Vec::new();
    let mut lines = Vec::new();
    let mut failures = 0;
    let mut not_checked = false;
    for joint in contacts {
        let pair = joint
            .get("pair")
            .and_then(Value::as_array)
            .filter(|p| p.len() == 2);
        let id = pair.map_or_else(
            || "joints.json contacts[|]".into(),
            |pair| crate::model::contact_key(pair),
        );
        let mut record = Record::new(
            id,
            "relations",
            env!("CARGO_PKG_VERSION"),
            Judged::NotApplicable,
            EvidenceClass::Unknown,
        );
        let cfg = &joint["coaxial"];
        let Some(pair) = pair else {
            not_checked = true;
            lines.push("NOT CHECKED coaxial joint: pair must name two parts".into());
            let _ = scad_core::record::push(&record, &mut records);
            continue;
        };
        let names = [
            pair[0].as_str().unwrap_or(""),
            pair[1].as_str().unwrap_or(""),
        ];
        let (Some(axis), Some(angle_tol), Some(offset_tol)) = (
            cfg.get("axis"),
            cfg.get("angle_tol_deg"),
            cfg.get("offset_tol_mm"),
        ) else {
            not_checked = true;
            lines.push(format!(
                "NOT CHECKED coaxial {} ~ {}: missing axis or tolerance",
                names[0], names[1]
            ));
            let _ = scad_core::record::push(&record, &mut records);
            continue;
        };
        let mut relation = serde_json::json!({
            "type": "coaxial", "parts": names, "axis": axis,
            "angle_deg": angle_tol, "offset_mm": offset_tol
        });
        if let Some(near) = cfg.get("near") {
            relation["near"] = near.clone();
        }
        match check(&relation, &mut cache, model, pos) {
            Ok((tag, head, detail)) => {
                let failed = !detail.is_empty();
                failures += usize::from(failed);
                record.verdict = if failed { Judged::Fail } else { Judged::Pass };
                record.evidence_class = EvidenceClass::Measured;
                lines.push(format!(
                    "{} {tag}: {head}",
                    if failed { "FAIL" } else { "PASS" }
                ));
                lines.extend(detail.into_iter().map(|message| format!("  {message}")));
            }
            Err(error) => {
                not_checked = true;
                lines.push(format!(
                    "NOT CHECKED coaxial {} ~ {}: {error}",
                    names[0], names[1]
                ));
            }
        }
        if scad_core::record::push(&record, &mut records).is_err() && record.verdict == Judged::Pass
        {
            record.verdict = Judged::Inconclusive;
            let _ = scad_core::record::push(&record, &mut records);
        }
    }
    let verdict = if failures > 0 {
        Verdict::Fail
    } else if not_checked {
        Verdict::Inconclusive("coaxial-data-missing".into())
    } else if scad_core::record::downgraded(&records) {
        Verdict::Inconclusive("record-inconclusive".into())
    } else {
        if judged_contact_count == 0 {
            Verdict::Done
        } else {
            judged_pass(judged_contact_count)
        }
    };
    let mut outcome = Outcome::new(verdict, lines);
    outcome.json = Some(serde_json::json!({"records": records}));
    outcome
}

fn judged_pass(count: usize) -> Verdict {
    scad_core::Checked::new(count).map_or(Verdict::Done, Verdict::Passed)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// A 20 x 20 x 2 mm plate at height `z`, so the largest flat face is unambiguous.
    fn plate(path: &Path, z: f64) {
        let v = |x: f64, y: f64, h: f64| [x * 20.0, y * 20.0, z + h * 2.0];
        let mesh = Mesh {
            vertices: vec![
                v(0., 0., 0.),
                v(1., 0., 0.),
                v(1., 1., 0.),
                v(0., 1., 0.),
                v(0., 0., 1.),
                v(1., 0., 1.),
                v(1., 1., 1.),
                v(0., 1., 1.),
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
        };
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut file = fs::File::create(path).unwrap();
        scad_mesh::write_stl(&mut file, &mesh).unwrap();
    }

    fn cylinder(path: &Path, x_offset: f64) {
        let n = 32_u32;
        let mut vertices = Vec::new();
        for z in [0.0, 10.0] {
            for i in 0..n {
                let angle = std::f64::consts::TAU * f64::from(i) / f64::from(n);
                vertices.push([x_offset + angle.cos() * 5.0, angle.sin() * 5.0, z]);
            }
        }
        let mut faces = Vec::new();
        for i in 0..n {
            let j = (i + 1) % n;
            faces.push([i, j, n + j]);
            faces.push([i, n + j, n + i]);
        }
        let mesh = Mesh { vertices, faces };
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut file = fs::File::create(path).unwrap();
        scad_mesh::write_stl(&mut file, &mesh).unwrap();
    }

    fn coaxial_case(offset: f64, axis: Option<Value>) -> Outcome {
        let root =
            Temp(std::env::temp_dir().join(format!("scad-coaxial-{}", scad_core::unique_suffix())));
        fs::create_dir_all(&root.0).unwrap();
        let mut coaxial = serde_json::json!({"angle_tol_deg": 0.5, "offset_tol_mm": 0.1});
        if let Some(axis) = axis {
            coaxial["axis"] = axis;
        }
        fs::write(
            root.0.join("joints.json"),
            serde_json::json!({"contacts":[{"pair":["bore","pin"],"coaxial":coaxial}]}).to_string(),
        )
        .unwrap();
        let paths = vec![root.0.join("bore.stl"), root.0.join("pin.stl")];
        cylinder(&paths[0], 0.0);
        cylinder(&paths[1], offset);
        run_coaxial_positioned(&root.0, Some(&paths))
    }

    #[test]
    fn joint_coaxial_record_passes_within_locked_tolerance() {
        let outcome = coaxial_case(0.05, Some(serde_json::json!([0, 0, 1])));
        assert!(outcome.verdict.is_pass(), "{outcome:?}");
        let records = outcome.json.unwrap()["records"].as_array().unwrap().clone();
        assert_eq!(records[0]["id"], "joints.json contacts[bore|pin]");
        assert_eq!(records[0]["verdict"], "PASS");
    }

    #[test]
    fn joint_coaxial_record_fails_when_offset_exceeds_tolerance() {
        let outcome = coaxial_case(0.3, Some(serde_json::json!([0, 0, 1])));
        assert_eq!(outcome.verdict, Verdict::Fail, "{outcome:?}");
        assert!(
            outcome
                .lines
                .iter()
                .any(|line| line.contains("bore ~ pin") && line.contains("0.300 mm")),
            "{outcome:?}"
        );
    }

    #[test]
    fn joint_coaxial_missing_axis_is_not_checked() {
        let outcome = coaxial_case(0.0, None);
        assert_eq!(
            outcome.verdict,
            Verdict::Inconclusive("coaxial-data-missing".into())
        );
        assert_eq!(EXIT_MAP.code_for(&outcome.verdict), 5);
        let records = outcome.json.unwrap()["records"].as_array().unwrap().clone();
        assert_eq!(records[0]["verdict"], "NOT_APPLICABLE");
    }

    #[test]
    fn joint_coaxial_missing_limit_is_not_checked() {
        let root =
            Temp(std::env::temp_dir().join(format!("scad-coaxial-{}", scad_core::unique_suffix())));
        fs::create_dir_all(&root.0).unwrap();
        fs::write(
            root.0.join("joints.json"),
            r#"{"contacts":[{"pair":["bore","pin"],"coaxial":{"axis":[0,0,1],"angle_tol_deg":0.5}}]}"#,
        )
        .unwrap();
        let paths = vec![root.0.join("bore.stl"), root.0.join("pin.stl")];
        cylinder(&paths[0], 0.0);
        cylinder(&paths[1], 0.0);
        let outcome = run_coaxial_positioned(&root.0, Some(&paths));
        assert_eq!(
            outcome.verdict,
            Verdict::Inconclusive("coaxial-data-missing".into())
        );
        assert_eq!(EXIT_MAP.code_for(&outcome.verdict), 5);
        let records = outcome.json.unwrap()["records"].as_array().unwrap().clone();
        assert_eq!(records[0]["verdict"], "NOT_APPLICABLE");
    }

    #[test]
    fn one_unchecked_coaxial_joint_downgrades_a_checked_pass() {
        let root =
            Temp(std::env::temp_dir().join(format!("scad-coaxial-{}", scad_core::unique_suffix())));
        fs::create_dir_all(&root.0).unwrap();
        fs::write(
            root.0.join("joints.json"),
            r#"{"contacts":[{"pair":["a","b"],"coaxial":{"axis":[0,0,1],"angle_tol_deg":0.5,"offset_tol_mm":0.1}},{"pair":["c","d"],"coaxial":{"axis":[0,0,1],"angle_tol_deg":0.5}}]}"#,
        )
        .unwrap();
        let paths = ["a", "b", "c", "d"]
            .into_iter()
            .map(|name| root.0.join(format!("{name}.stl")))
            .collect::<Vec<_>>();
        for path in &paths {
            cylinder(path, 0.0);
        }
        let outcome = run_coaxial_positioned(&root.0, Some(&paths));
        assert_eq!(
            outcome.verdict,
            Verdict::Inconclusive("coaxial-data-missing".into())
        );
        assert_eq!(EXIT_MAP.code_for(&outcome.verdict), 5);
        assert!(outcome.lines.iter().any(|line| line.starts_with("PASS ")));
        assert!(
            outcome
                .lines
                .iter()
                .any(|line| line.starts_with("NOT CHECKED"))
        );
    }

    /// A project with relations.json declaring `parts` parallel, and these positioned STLs
    /// (relative to the project; separate directories allow case-only duplicates on macOS).
    fn run_case(parts: [&str; 2], stls: &[&str]) -> Outcome {
        let root = Temp(
            std::env::temp_dir().join(format!("scad-relations-{}", scad_core::unique_suffix())),
        );
        let rel = serde_json::json!({"relations": [{"type": "parallel", "parts": parts}]});
        fs::create_dir_all(&root.0).unwrap();
        fs::write(root.0.join("relations.json"), rel.to_string()).unwrap();
        let paths: Vec<PathBuf> = stls.iter().map(|s| root.0.join(s)).collect();
        for (i, path) in paths.iter().enumerate() {
            plate(path, 10.0 * i as f64);
        }
        run_positioned(&root.0, Path::new("relations.json"), Some(&paths))
    }

    #[test]
    fn case_differing_name_resolves_to_the_positioned_part() {
        let o = run_case(["arm", "base"], &["a/Arm.stl", "b/base.stl"]);
        assert!(o.verdict.is_pass(), "{o:?}");
        assert!(o.lines[0].starts_with("OK   parallel arm ~ base"), "{o:?}");
    }

    #[test]
    fn two_parallel_relations_pin_two_judgements() {
        let root = Temp(
            std::env::temp_dir().join(format!("scad-rel-count-{}", scad_core::unique_suffix())),
        );
        fs::create_dir_all(&root.0).unwrap();
        fs::write(root.0.join("relations.json"), r#"{"relations":[{"type":"parallel","parts":["a","b"]},{"type":"parallel","parts":["a","b"]}]}"#).unwrap();
        let paths = vec![root.0.join("a.stl"), root.0.join("b.stl")];
        plate(&paths[0], 0.0);
        plate(&paths[1], 10.0);
        let o = run_positioned(&root.0, Path::new("relations.json"), Some(&paths));
        assert_eq!(
            o.verdict,
            Verdict::Passed(scad_core::Checked::new(2).unwrap())
        ); // 2 declared relations
    }

    #[test]
    fn case_only_duplicates_are_an_ambiguous_usage_error() {
        let o = run_case(["ARM", "base"], &["a/Arm.stl", "b/arm.stl", "c/base.stl"]);
        assert_eq!(EXIT_MAP.code_for(&o.verdict), 4, "{o:?}");
        assert!(o.stderr_lines[0].contains("ambiguous"), "{o:?}");
    }

    #[test]
    fn ghost_part_is_a_usage_error() {
        let o = run_case(["ghost", "base"], &["b/base.stl"]);
        assert_eq!(EXIT_MAP.code_for(&o.verdict), 4, "{o:?}");
        assert!(
            o.stderr_lines[0].contains("no positioned part 'ghost'"),
            "{o:?}"
        );
    }
}
